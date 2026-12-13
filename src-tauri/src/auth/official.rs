mod ms_auth;
mod skin_download;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use sqlite::{Connection, State};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::sleep;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use tokio::time::Instant;

use super::AccountInfo;
use ms_auth::{
    authenticate_with_minecraft, authenticate_with_xbox_live, check_mc_purchase, get_device_code,
    get_minecraft_profile, get_xsts_token, poll_for_token, refresh_access_token, TokenResponse,
};

pub use skin_download::{
    download_littleskin_skin, download_littleskin_skin_with_name, download_skin_blocking,
};

/// 微软登录取消标志：当用户关闭登录对话框时设置为 true
static MS_LOGIN_CANCELLED: AtomicBool = AtomicBool::new(false);

const CLIENT_ID: &str = "1662e9cb-e526-4bea-8237-11526075b7f3";

/// 设备代码信息，返回给前端展示
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCodeInfo {
    pub user_code: String,
    pub verification_uri: String,
    pub device_code: String,
    pub interval: u64,
    pub expires_in: u64,
}

/*
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 初始化 SQLite 数据库
    let connection = setup_database()?;
    let client = Client::new();
    let client_id = "1662e9cb-e526-4bea-8237-11526075b7f3";

    // 从上到下分别是：添加新账户，检查刷新过期账户，手动下载账号皮肤
    add_new_account(&client, &connection, client_id,).await?;
    check_account_time(&client, &connection, client_id,"Elanda_seaweeds").await?;
    download_player_skin(&client, "6e75722406c4461fb917cf32ace6790c").await?;
    Ok(())
}
*/

// 初始化数据库
fn setup_database() -> Result<Connection, Box<dyn std::error::Error>> {
    let connection = sqlite::open(super::db_path())?;
    connection.execute(
        "CREATE TABLE IF NOT EXISTS accounts (
            uuid TEXT PRIMARY KEY,
            username TEXT,
            refresh_token TEXT,
            access_token TEXT,
            time INTEGER
        )",
    )?;
    Ok(connection)
}

// 将账户信息保存到数据库
fn save_account_info(
    connection: &Connection,
    username: &str,
    uuid: &str,
    refresh_token: &str,
    access_token: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let current_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    connection.execute(format!(
        "INSERT OR REPLACE INTO accounts (uuid, username, refresh_token, access_token, time) VALUES ('{}', '{}', '{}', '{}', '{}')",
        uuid, username, refresh_token, access_token, current_time
    ))?;
    Ok(())
}
async fn check_account_time(
    client: &Client,
    connection: &Connection,
    client_id: &str,
    username: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let query = format!(
        "SELECT uuid, refresh_token, access_token, time FROM accounts WHERE username = '{}'",
        username
    );
    let mut stmt = connection.prepare(query)?;

    if let State::Row = stmt.next()? {
        let uuid: String = stmt.read::<String, _>(0)?;
        let refresh_token: String = stmt.read::<String, _>(1)?;
        let _access_token: String = stmt.read::<String, _>(2)?;
        let last_login_time: i64 = stmt.read::<i64, _>(3)?;

        let current_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();

        if current_time - last_login_time as u64 > 29 * 24 * 3600 {
            // Token is older than 29 days, re-login using device code flow
            println!("Token is older than 29 days, initiating device code flow...");

            let device_code_response = get_device_code(client, client_id).await?;
            println!(
                "Please visit {} and enter code: {}",
                device_code_response.verification_uri, device_code_response.user_code
            );

            let token_response = poll_for_token(
                client,
                client_id,
                &device_code_response.device_code,
                device_code_response.interval,
            )
            .await?;

            let xbox_token_response = authenticate_with_xbox_live(client, &token_response.access_token).await?;
            let xsts_token_response = get_xsts_token(client, &xbox_token_response.token).await?;
            let minecraft_login_response = authenticate_with_minecraft(
                client,
                &xbox_token_response.display_claims.xui[0].uhs,
                &xsts_token_response.token,
            )
            .await?;

            save_account_info(
                connection,
                username,
                &uuid,
                &token_response.refresh_token,
                &minecraft_login_response.access_token,
            )?;

            println!("Device code flow completed. Tokens updated.");
        } else if current_time - last_login_time as u64 > 11 * 3600 {
            // Token is older than 11 hours, refresh it
            println!("Token is older than 11 hours, refreshing access token...");

            let refreshed_token_response =
                refresh_access_token(client, client_id, &refresh_token).await?;

            save_account_info(
                connection,
                username,
                &uuid,
                &refreshed_token_response.refresh_token,
                &refreshed_token_response.access_token,
            )?;

            println!("Access token refreshed.");
        } else {
            println!("Token is still valid.");
        }
    } else {
        println!("No account found with username: {}", username);
    }

    Ok(())
}
async fn download_player_skin(
    client: &Client,
    uuid: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    // 皮肤存到配置目录下的 skins 子目录
    let profile_dir = format!("{}/skins", super::config_dir());
    fs::create_dir_all(&profile_dir)?;

    // Get player profile to check if skin exists
    let profile_response = client
        .get(&format!(
            "https://sessionserver.mojang.com/session/minecraft/profile/{}",
            uuid
        ))
        .send()
        .await?;

    if !profile_response.status().is_success() {
        return Err("Failed to fetch player profile".into());
    }

    let profile_json: serde_json::Value = profile_response.json().await?;
    let properties = profile_json["properties"]
        .as_array()
        .ok_or("No properties found in profile")?;

    // Find the textures property
    let textures_property = properties
        .iter()
        .find(|p| p["name"].as_str() == Some("textures"))
        .ok_or("No textures property found")?;

    // Decode the base64 textures value
    let textures_base64 = textures_property["value"]
        .as_str()
        .ok_or("Textures value is not a string")?;
    let decoded = BASE64.decode(textures_base64)?;
    let textures_json: serde_json::Value = serde_json::from_slice(&decoded)?;

    // Get the skin URL
    let skin_url = textures_json["textures"]["SKIN"]["url"]
        .as_str()
        .ok_or("No skin URL found in textures")?;

    // Download the skin image
    let skin_response = client.get(skin_url).send().await?;
    if !skin_response.status().is_success() {
        return Err("Failed to download skin".into());
    }

    // Save the skin to file
    let skin_bytes = skin_response.bytes().await?;
    let skin_path = format!("{}/{}.png", profile_dir, uuid);
    fs::write(skin_path, skin_bytes)?;

    Ok(())
}

/// 将 UUID 转换为标准格式（带连字符）
fn is_valid_uuid_char(c: char) -> bool {
    matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F' | '-')
}

fn is_valid_uuid(uuid: &str) -> bool {
    if !uuid.chars().all(is_valid_uuid_char) {
        return false;
    }
    let clean: String = uuid.chars().filter(|c| *c != '-').collect();
    if clean.len() != 32 {
        return false;
    }
    clean.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F'))
}

fn format_uuid_with_hyphens(uuid: &str) -> String {
    let clean: String = uuid
        .chars()
        .filter(|c| matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F'))
        .collect();
    if clean.len() == 32 {
        format!(
            "{}-{}-{}-{}-{}",
            &clean[0..8],
            &clean[8..12],
            &clean[12..16],
            &clean[16..20],
            &clean[20..32]
        )
    } else {
        clean
    }
}

fn format_uuid_without_hyphens(uuid: &str) -> String {
    uuid.chars()
        .filter(|c| matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F'))
        .collect()
}

fn build_safe_skin_path(skins_dir: &std::path::Path, filename: &str) -> Option<std::path::PathBuf> {
    let candidate = skins_dir.join(format!("{}.png", filename));

    let canonical_skins_dir = match skins_dir.canonicalize() {
        Ok(p) => p,
        Err(ref e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return None,
    };

    let parent = candidate.parent()?;
    let canonical_parent = match parent.canonicalize() {
        Ok(p) => p,
        Err(ref e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return None,
    };

    let canonical_candidate = canonical_parent.join(candidate.file_name()?);

    if canonical_candidate.starts_with(&canonical_skins_dir) {
        Some(canonical_candidate)
    } else {
        None
    }
}

/// Tauri 命令：重新下载 LittleSkin 皮肤（用于前端皮肤显示失败时刷新）
#[tauri::command]
pub fn redownload_littleskin_skin(uuid: String) -> Result<(), String> {
    eprintln!("[LittleSkin皮肤] 前端请求重新下载皮肤: {}", uuid);
    download_littleskin_skin(&uuid)
}

/// Tauri 命令：读取本地皮肤 PNG 文件，返回 base64（供前端 3D 展示）
///
/// 兼容多种 UUID 格式：优先按传入的 UUID 查找，然后尝试带/不带连字符的格式
#[tauri::command]
pub fn get_skin_base64(uuid: String) -> Result<String, String> {
    if !is_valid_uuid(&uuid) {
        return Err("无效的 UUID 格式".to_string());
    }

    let skins_dir = std::path::PathBuf::from(super::config_dir()).join("skins");

    let uuid_with_hyphens = format_uuid_with_hyphens(&uuid);
    let uuid_without_hyphens = format_uuid_without_hyphens(&uuid);

    let mut candidates: Vec<String> = vec![uuid.clone()];
    if uuid != uuid_with_hyphens {
        candidates.push(uuid_with_hyphens);
    }
    if uuid != uuid_without_hyphens {
        candidates.push(uuid_without_hyphens);
    }

    let mut last_error: Option<String> = None;
    for candidate in &candidates {
        if !is_valid_uuid(candidate) {
            continue;
        }
        let Some(safe_path) = build_safe_skin_path(&skins_dir, candidate) else {
            continue;
        };
        eprintln!("[皮肤读取] 尝试路径: {}", safe_path.display());
        match std::fs::read(&safe_path) {
            Ok(bytes) => {
                let b64 = BASE64.encode(&bytes);
                eprintln!(
                    "[皮肤读取] 成功读取: {} ({} bytes)",
                    safe_path.display(),
                    bytes.len()
                );
                return Ok(format!("data:image/png;base64,{}", b64));
            }
            Err(e) => {
                last_error = Some(format!("读取皮肤文件失败: {}", e));
                eprintln!("[皮肤读取] 失败 {}: {}", safe_path.display(), e);
            }
        }
    }

    Err(last_error.unwrap_or_else(|| "皮肤文件不存在".to_string()))
}

/// 删除本地磁盘上的玩家皮肤缓存文件（当账号从 official.rs 数据库中移除时调用，清理残留文件）
/// 会尝试多种 UUID 格式（带/不带连字符），返回成功删除的文件数量
#[tauri::command]
pub fn delete_cached_skin(uuid: String) -> Result<usize, String> {
    if !is_valid_uuid(&uuid) {
        return Err("无效的 UUID 格式".to_string());
    }

    let skins_dir = std::path::PathBuf::from(super::config_dir()).join("skins");

    let uuid_with_hyphens = format_uuid_with_hyphens(&uuid);
    let uuid_without_hyphens = format_uuid_without_hyphens(&uuid);

    let mut candidates: Vec<String> = vec![uuid.clone()];
    if uuid != uuid_with_hyphens {
        candidates.push(uuid_with_hyphens);
    }
    if uuid != uuid_without_hyphens {
        candidates.push(uuid_without_hyphens);
    }

    let mut deleted_count: usize = 0;
    for candidate in &candidates {
        if !is_valid_uuid(candidate) {
            continue;
        }
        let Some(safe_path) = build_safe_skin_path(&skins_dir, candidate) else {
            continue;
        };
        match std::fs::remove_file(&safe_path) {
            Ok(()) => {
                eprintln!(
                    "[正版检测-清理] 已删除残留皮肤文件: {}",
                    safe_path.display()
                );
                deleted_count += 1;
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                eprintln!(
                    "[正版检测-清理] 删除皮肤文件失败 {}: {}",
                    safe_path.display(),
                    e
                );
            }
        }
    }

    if deleted_count > 0 {
        eprintln!(
            "[正版检测-清理] UUID={} 的皮肤缓存清理完毕，共删除 {} 个文件",
            uuid, deleted_count
        );
    } else {
        eprintln!(
            "[正版检测-清理] UUID={} 没有找到残留的皮肤文件（可能从未下载过）",
            uuid
        );
    }
    Ok(deleted_count)
}
async fn add_new_account(
    client: &Client,
    connection: &Connection,
    client_id: &str,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    println!("开始新账户登录流程...");

    // 1. 获取设备代码
    let device_code_response = get_device_code(client, client_id).await?;
    println!(
        "请访问 {} 并输入代码: {}",
        device_code_response.verification_uri, device_code_response.user_code
    );

    // 记录开始时间
    let start_time = Instant::now();
    let timeout = Duration::from_secs(300); // 5 分钟超时

    loop {
        // 检查是否超时
        if start_time.elapsed() >= timeout {
            return Err("登录超时".into());
        }

        // 2. 轮询获取token
        let token_response = poll_for_token(
            client,
            client_id,
            &device_code_response.device_code,
            device_code_response.interval,
        )
        .await;

        match token_response {
            Ok(token) => {
                // 3. Xbox Live认证
                let xbox_token_response =
                    authenticate_with_xbox_live(client, &token.access_token).await?;

                // 4. 获取XSTS token
                let xsts_token_response = get_xsts_token(client, &xbox_token_response.token).await?;

                // 5. Minecraft认证
                let minecraft_login_response = authenticate_with_minecraft(
                    client,
                    &xbox_token_response.display_claims.xui[0].uhs,
                    &xsts_token_response.token,
                )
                .await?;

                // 6. 检查是否拥有Minecraft
                let purchase_status =
                    check_mc_purchase(client, &minecraft_login_response.access_token).await?;
                if purchase_status.contains("还没有购买") {
                    return Err(purchase_status.into());
                }

                // 7. 获取Minecraft个人资料
                let profile =
                    get_minecraft_profile(client, &minecraft_login_response.access_token).await?;

                // 8. 下载玩家皮肤
                download_player_skin(client, &profile.id).await?;

                // 9. 保存账户信息到数据库
                save_account_info(
                    connection,
                    &profile.name,
                    &profile.id,
                    &token.refresh_token,
                    &minecraft_login_response.access_token,
                )?;

                // 返回用户名和UUID
                return Ok((profile.name, profile.id));
            }
            Err(_) => {
                // 如果未成功获取token，继续等待
                sleep(Duration::from_secs(device_code_response.interval)).await;
            }
        }
    }
}

// ======================== Tauri Commands ========================

/// 构造带连接超时和读取超时的 HTTP 客户端，避免断网时无限卡死
fn build_http_client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("无法创建 HTTP 客户端: {}", e))
}

/// 将 reqwest 网络错误转换为对用户友好的中文提示
fn friendly_net_err(e: impl std::fmt::Display) -> String {
    let msg = e.to_string();
    if msg.contains("connect")
        || msg.contains("connection")
        || msg.contains("timed out")
        || msg.contains("timeout")
        || msg.contains("dns")
        || msg.contains("resolve")
    {
        format!("网络连接失败，请检查您的网络后重试（{}）", msg)
    } else {
        msg
    }
}

/// 第一步：请求设备代码，前端展示 user_code 和 verification_uri
#[tauri::command]
pub async fn ms_request_device_code() -> Result<DeviceCodeInfo, String> {
    eprintln!("[正版检测] 步骤4：⟡ 进入强制重新登录流程！请求设备授权码...");
    // 重置取消标志（新的一次登录流程开始）
    MS_LOGIN_CANCELLED.store(false, Ordering::SeqCst);
    let client = build_http_client()?;
    let resp = get_device_code(&client, CLIENT_ID)
        .await
        .map_err(|e| friendly_net_err(e))?;
    eprintln!(
        "[正版检测] 步骤4：✓ 设备码获取成功！user_code={}, verification_uri={}, 有效期={}秒",
        resp.user_code, resp.verification_uri, resp.expires_in
    );
    // 自动打开浏览器让用户授权
    let _ = webbrowser::open(&resp.verification_uri);
    Ok(DeviceCodeInfo {
        user_code: resp.user_code,
        verification_uri: resp.verification_uri,
        device_code: resp.device_code,
        interval: resp.interval,
        expires_in: resp.expires_in,
    })
}

/// 第二步：轮询等待用户授权，完成后走完整认证链并返回 AccountInfo
#[tauri::command]
pub async fn ms_poll_and_login(device_code: String, interval: u64) -> Result<AccountInfo, String> {
    eprintln!("[正版检测] 步骤4：开始轮询微软登录授权（间隔={}秒，超时=300秒）", interval);
    let client = build_http_client()?;
    let start_time = Instant::now();
    let timeout = Duration::from_secs(300); // 5 分钟超时
    let mut poll_count: u32 = 0;

    loop {
        // 检查用户是否已取消登录
        if MS_LOGIN_CANCELLED.load(Ordering::SeqCst) {
            eprintln!("[正版检测] 步骤4：✗ 用户取消了登录");
            return Err("已取消登录".to_string());
        }

        if start_time.elapsed() >= timeout {
            eprintln!("[正版检测] 步骤4：✗ 登录超时（超过5分钟）");
            return Err("登录超时，请重试".to_string());
        }

        sleep(Duration::from_secs(interval)).await;

        // sleep 之后再次检查取消状态
        if MS_LOGIN_CANCELLED.load(Ordering::SeqCst) {
            eprintln!("[正版检测] 步骤4：✗ 用户取消了登录");
            return Err("已取消登录".to_string());
        }

        poll_count += 1;
        if poll_count % 10 == 1 {
            eprintln!("[正版检测] 步骤4：轮询中... 第{}次请求（已等待约{}秒）", poll_count, poll_count * interval as u32);
        }

        // 单次轮询尝试
        let params = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", CLIENT_ID),
            ("device_code", device_code.as_str()),
        ];
        let response = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&params)
            .send()
            .await
            .map_err(|e| friendly_net_err(e))?;

        if !response.status().is_success() {
            continue; // 用户尚未授权，继续轮询
        }

        eprintln!("[正版检测] 步骤4：✓ 用户已授权！Microsoft Token 获取成功（第{}次轮询）", poll_count);

        let token: TokenResponse = response
            .json()
            .await
            .map_err(|e| format!("解析 Token 失败: {}", e))?;

        // Xbox Live 认证
        eprintln!("[正版检测] 步骤4：正在进行 Xbox Live 认证...");
        let xbox = authenticate_with_xbox_live(&client, &token.access_token)
            .await
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("connect")
                    || msg.contains("timed out")
                    || msg.contains("timeout")
                    || msg.contains("dns")
                    || msg.contains("resolve")
                {
                    format!("网络连接失败，请检查您的网络后重试（{}）", msg)
                } else {
                    format!("Xbox Live 认证失败: {}", msg)
                }
            })?;
        eprintln!("[正版检测] 步骤4：✓ Xbox Live 认证成功");

        // XSTS Token
        eprintln!("[正版检测] 步骤4：正在获取 XSTS Token...");
        let xsts = get_xsts_token(&client, &xbox.token)
            .await
            .map_err(|e| format!("XSTS 认证失败: {}", e))?;
        eprintln!("[正版检测] 步骤4：✓ XSTS Token 获取成功");

        // Minecraft 认证
        let uhs = xbox.display_claims.xui.first()
            .map(|x| x.uhs.clone())
            .ok_or_else(|| "Xbox Live 认证返回的 xui 为空".to_string())?;
        eprintln!("[正版检测] 步骤4：正在进行 Minecraft 服务端认证...");
        let mc_login = authenticate_with_minecraft(
            &client,
            &uhs,
            &xsts.token,
        )
        .await
        .map_err(|e| format!("Minecraft 认证失败: {}", e))?;
        eprintln!("[正版检测] 步骤4：✓ Minecraft 认证成功");

        // 检查是否拥有 Minecraft
        eprintln!("[正版检测] 步骤4：正在检查 Minecraft 购买状态...");
        let purchase = check_mc_purchase(&client, &mc_login.access_token)
            .await
            .map_err(|e| format!("检查购买状态失败: {}", e))?;
        if purchase.contains("还没有购买") {
            eprintln!("[正版检测] 步骤4：✗ 该微软账号尚未购买 Minecraft");
            return Err(purchase);
        }
        eprintln!("[正版检测] 步骤4：✓ 购买状态正常");

        // 获取 Minecraft 个人资料
        eprintln!("[正版检测] 步骤4：正在获取 Minecraft 个人资料...");
        let profile = get_minecraft_profile(&client, &mc_login.access_token)
            .await
            .map_err(|e| format!("获取 Minecraft 资料失败: {}", e))?;
        eprintln!("[正版检测] 步骤4：✓ 获取个人资料成功！玩家名={}, UUID={}", profile.name, profile.id);

        // 构造返回值（先于数据库/皮肤操作，确保即使后续失败也能返回）
        let account_info = AccountInfo {
            name: profile.name.clone(),
            uuid: profile.id.clone(),
            auth_type: "microsoft".to_string(),
            access_token: mc_login.access_token.clone(),
            skin_url: Some(profile.id.clone()),
        };

        // 保存到数据库（非致命，通过 spawn_blocking 隔离 sqlite 线程安全问题）
        let db_name = profile.name.clone();
        let db_id = profile.id.clone();
        let db_refresh = token.refresh_token.clone();
        let db_access = mc_login.access_token.clone();
        let db_result = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let connection = setup_database().map_err(|e| e.to_string())?;
            save_account_info(&connection, &db_name, &db_id, &db_refresh, &db_access)
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .await;
        match db_result {
            Ok(Ok(())) => eprintln!("[正版检测] 步骤4：✓ 账号信息已保存到数据库"),
            Ok(Err(e)) => eprintln!("[MS登录] 数据库保存失败(非致命): {}", e),
            Err(e) => eprintln!("[MS登录] 数据库任务崩溃(非致命): {}", e),
        }

        // 下载皮肤（非致命）
        match download_player_skin(&client, &profile.id).await {
            Ok(()) => eprintln!("[正版检测] 步骤4：✓ 玩家皮肤下载完成"),
            Err(e) => eprintln!("[MS登录] 皮肤下载失败(非致命): {}", e),
        }

        eprintln!("[正版检测] 步骤4：✅ 强制重新登录流程完成！玩家={} 登录成功", profile.name);
        return Ok(account_info);
    }
}

/// 用户关闭登录对话框时调用：中止后台的轮询循环
#[tauri::command]
pub fn ms_cancel_login() -> Result<(), String> {
    MS_LOGIN_CANCELLED.store(true, Ordering::SeqCst);
    Ok(())
}

// ============== 皮肤/披风管理（基于 Minecraft Services API） ==============

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MCSkinInfo {
    pub id: String,
    pub state: String, // ACTIVE / INACTIVE
    pub url: String,
    pub variant: String, // classic / slim
    pub alias: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MCCapeInfo {
    pub id: String,
    pub state: String, // ACTIVE / INACTIVE
    pub url: String,
    pub alias: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MCSkinCapeProfile {
    pub skins: Vec<MCSkinInfo>,
    pub capes: Vec<MCCapeInfo>,
}

#[derive(Serialize, Deserialize, Debug)]
struct MCFullProfileResponse {
    id: String,
    name: String,
    skins: Option<Vec<MCFullSkin>>,
    capes: Option<Vec<MCFullCape>>,
}

#[derive(Serialize, Deserialize, Debug)]
struct MCFullSkin {
    id: String,
    state: String,
    url: String,
    variant: Option<String>,
    alias: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
struct MCFullCape {
    id: String,
    state: String,
    url: String,
    alias: Option<String>,
}

/// 获取 Minecraft 完整资料（皮肤列表 + 披风列表）
#[tauri::command]
pub async fn ms_get_skins_and_capes(access_token: String) -> Result<MCSkinCapeProfile, String> {
    eprintln!("[正版检测] 步骤2：调用皮肤披风模块试探 access_token 有效性");
    if access_token.trim().is_empty() {
        eprintln!("[正版检测] 步骤2：✗ access_token 为空字符串！直接返回失败");
        return Err("账户 access_token 不存在，请重新登录".to_string());
    }
    // 打印 token 的前8位和后4位，方便调试但不泄露完整 token
    let token_len = access_token.len();
    let token_preview = if token_len >= 12 {
        format!(
            "{}...{} (长度={})",
            &access_token[0..8],
            &access_token[token_len - 4..],
            token_len
        )
    } else {
        format!("(长度={})", token_len)
    };
    eprintln!("[正版检测] 步骤2：正在请求 Minecraft Services API，token={}", token_preview);

    let client = build_http_client()?;
    let resp = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| {
            let err = friendly_net_err(e);
            eprintln!("[正版检测] 步骤2：✗ 网络请求失败 -> {}", err);
            err
        })?;

    if !resp.status().is_success() {
        let status = resp.status();
        let err_msg = format!("获取皮肤资料失败 (HTTP {})", status);
        if status.as_u16() == 401 {
            eprintln!("[正版检测] 步骤2：✗ HTTP 401 Unauthorized -> access_token 已过期或无效，需要重新登录");
        } else {
            eprintln!("[正版检测] 步骤2：✗ HTTP {} -> {}", status, err_msg);
        }
        return Err(err_msg);
    }

    let profile: MCFullProfileResponse = resp
        .json()
        .await
        .map_err(|e| format!("解析皮肤资料失败: {}", e))?;

    let skins_count = profile.skins.as_ref().map(|s| s.len()).unwrap_or(0);
    let capes_count = profile.capes.as_ref().map(|c| c.len()).unwrap_or(0);
    eprintln!(
        "[正版检测] 步骤2：✓ 皮肤披风获取成功！玩家={}, 皮肤数={}, 披风数={} -> 账号正常，无需重新登录",
        profile.name, skins_count, capes_count
    );

    let skins: Vec<MCSkinInfo> = profile
        .skins
        .unwrap_or_default()
        .into_iter()
        .map(|s| MCSkinInfo {
            id: s.id,
            state: s.state,
            url: if s.url.starts_with("http://") {
                s.url.replacen("http://", "https://", 1)
            } else {
                s.url
            },
            variant: s.variant.unwrap_or_else(|| "classic".to_string()),
            alias: s.alias,
        })
        .collect();

    let capes: Vec<MCCapeInfo> = profile
        .capes
        .unwrap_or_default()
        .into_iter()
        .map(|c| MCCapeInfo {
            id: c.id,
            state: c.state,
            url: if c.url.starts_with("http://") {
                c.url.replacen("http://", "https://", 1)
            } else {
                c.url
            },
            alias: c.alias,
        })
        .collect();

    Ok(MCSkinCapeProfile { skins, capes })
}

/// 安全抓取指定 URL 的图片纹理（皮肤/披风）并返回 Base64 Data URL (data:image/png;base64,...)
/// 彻底解决 WebView2 跨域、CSP、防盗链及直连 Mojang CDN 失败导致的图片破损问题
#[tauri::command]
pub async fn fetch_texture_image_base64(url: String) -> Result<String, String> {
    use base64::Engine as _;
    let target_url = if url.starts_with("http://") {
        url.replacen("http://", "https://", 1)
    } else {
        url
    };

    let client = build_http_client()?;
    let resp = client
        .get(&target_url)
        .send()
        .await
        .map_err(|e| friendly_net_err(e))?;

    if !resp.status().is_success() {
        return Err(format!("抓取纹理图片失败 (HTTP {})", resp.status()));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取图片数据失败: {}", e))?;

    let base64_str = BASE64.encode(&bytes);
    Ok(format!("data:image/png;base64,{}", base64_str))
}

/// 上传新皮肤（PNG base64）并设置为当前皮肤
/// variant: "classic" 或 "slim"
#[tauri::command]
pub async fn ms_upload_skin(
    access_token: String,
    png_base64: String,
    variant: String,
) -> Result<String, String> {
    use base64::Engine as _;

    let client = build_http_client()?;

    // 解码 base64 -> 原始 PNG 字节
    let raw_png = BASE64
        .decode(png_base64.trim())
        .map_err(|e| format!("皮肤 base64 解码失败: {}", e))?;

    // ── 手动构造 multipart/form-data（不依赖 reqwest multipart feature）
    let boundary = "----RTLauncherSkinBoundaryXYZ123456";
    let mut body: Vec<u8> = Vec::new();

    // 第一部分：file (PNG 图片)
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: image/png\r\n\r\n");
    body.extend_from_slice(&raw_png);
    body.extend_from_slice(b"\r\n");

    // 第二部分：variant
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"variant\"\r\n\r\n");
    body.extend_from_slice(variant.as_bytes());
    body.extend_from_slice(b"\r\n");

    // 结束标记
    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());

    let resp = client
        .post("https://api.minecraftservices.com/minecraft/profile/skins")
        .bearer_auth(&access_token)
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(body)
        .send()
        .await
        .map_err(|e| friendly_net_err(e))?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("上传皮肤失败 (HTTP {}): {}", status, text));
    }

    // 上传成功后，从响应中解析并返回新皮肤 ID
    let profile: MCFullProfileResponse = resp
        .json()
        .await
        .map_err(|e| format!("解析上传响应失败: {}", e))?;

    // 找到新上传的皮肤（通常第一个 ACTIVE 就是新上传的）
    let new_skin_id = profile
        .skins
        .unwrap_or_default()
        .into_iter()
        .find(|s| s.state == "ACTIVE")
        .map(|s| s.id)
        .unwrap_or_else(|| "unknown".to_string());

    // 上传皮肤成功后，下载到本地（供 3D 展示）
    let uuid = profile.id.clone();
    let _ = download_skin_blocking(&uuid, "https://sessionserver.mojang.com", None);

    Ok(new_skin_id)
}

/// 激活指定皮肤（从已有皮肤列表中切换）
#[tauri::command]
pub async fn ms_activate_skin(
    access_token: String,
    skin_id: String,
    variant: String,
) -> Result<(), String> {
    let client = build_http_client()?;
    let body = serde_json::json!({ "variant": variant });
    let resp = client
        .put(&format!(
            "https://api.minecraftservices.com/minecraft/profile/skins/{}",
            skin_id
        ))
        .bearer_auth(&access_token)
        .json(&body)
        .send()
        .await
        .map_err(|e| friendly_net_err(e))?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("切换皮肤失败 (HTTP {}): {}", status, text));
    }
    Ok(())
}

/// 删除指定皮肤
#[tauri::command]
pub async fn ms_delete_skin(access_token: String, skin_id: String) -> Result<(), String> {
    let client = build_http_client()?;
    let resp = client
        .delete(&format!(
            "https://api.minecraftservices.com/minecraft/profile/skins/{}",
            skin_id
        ))
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| friendly_net_err(e))?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("删除皮肤失败 (HTTP {}): {}", status, text));
    }
    Ok(())
}

/// 设置激活披风（capeId 为空则取消激活）
#[tauri::command]
pub async fn ms_set_active_cape(access_token: String, cape_id: String) -> Result<(), String> {
    let client = build_http_client()?;

    let resp = if cape_id.is_empty() {
        // 取消激活披风
        client
            .delete("https://api.minecraftservices.com/minecraft/profile/capes/active")
            .bearer_auth(&access_token)
            .send()
            .await
            .map_err(|e| friendly_net_err(e))?
    } else {
        // 设置激活披风
        let body = serde_json::json!({ "capeId": cape_id });
        client
            .put("https://api.minecraftservices.com/minecraft/profile/capes/active")
            .bearer_auth(&access_token)
            .json(&body)
            .send()
            .await
            .map_err(|e| friendly_net_err(e))?
    };

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("设置披风失败 (HTTP {}): {}", status, text));
    }
    Ok(())
}

/// 尝试通过数据库中的 refresh_token 静默刷新微软账号
/// 成功：返回更新后的 AccountInfo（包含新的 access_token、name、uuid、skin_url）
/// 失败：返回错误（例如 "NO_REFRESH_TOKEN"、"REFRESH_FAILED" 等），表示必须重新走设备码授权流程
#[tauri::command]
pub async fn ms_silent_refresh_account(uuid: String) -> Result<AccountInfo, String> {
    eprintln!("[正版检测] 步骤3：尝试用 refresh_token 静默刷新账号 UUID={}", uuid);
    // ── 第一步：从数据库中取出 refresh_token（同步块内完成，避免非 Send 的 SQLite Statement/Connection 跨 await）──
    let (db_uuid, db_refresh_token): (String, String) = {
        let connection = setup_database().map_err(|e| format!("打开账户数据库失败: {}", e))?;
        let query = format!(
            "SELECT uuid, username, refresh_token, access_token, time FROM accounts WHERE uuid = '{}'",
            uuid.replace('\'', "''")
        );
        let mut stmt = connection.prepare(query).map_err(|e| e.to_string())?;

        if let State::Row = stmt.next().map_err(|e| e.to_string())? {
            let u: String = stmt.read::<String, _>(0).map_err(|e| e.to_string())?;
            let n: String = stmt.read::<String, _>(1).map_err(|e| e.to_string())?;
            let rt: String = stmt.read::<String, _>(2).map_err(|e| e.to_string())?;
            if rt.trim().is_empty() {
                eprintln!("[正版检测] 步骤3：✗ 数据库中 refresh_token 为空，无法静默刷新");
                return Err("NO_REFRESH_TOKEN".to_string());
            }
            eprintln!("[正版检测] 步骤3：从数据库读取到玩家名={}, refresh_token 存在 (长度={})", n, rt.len());
            (u, rt)
        } else {
            eprintln!("[正版检测] 步骤3：✗ 数据库中没有该 UUID 的账号记录，无法静默刷新");
            return Err("NO_REFRESH_TOKEN".to_string());
        }
        // stmt、connection 在这里离开作用域被 drop，不会保留到 await 之后
    };

    // ── 第二步：HTTP / await 部分（作用域中不再保留任何 db 相关对象）──
    let client = build_http_client().map_err(|e| e.to_string())?;

    eprintln!("[正版检测] 步骤3：正在请求 Microsoft Token 刷新接口...");
    // 2) 调用 Microsoft token endpoint 刷新 access_token
    let refreshed = refresh_access_token(&client, CLIENT_ID, &db_refresh_token)
        .await
        .map_err(|_| {
            eprintln!("[正版检测] 步骤3：✗ refresh_token 已失效，Microsoft Token 接口返回失败");
            "REFRESH_FAILED".to_string()
        })?;
    eprintln!("[正版检测] 步骤3：✓ Microsoft Token 刷新成功，新 access_token 长度={}", refreshed.access_token.len());

    eprintln!("[正版检测] 步骤3：正在走 Xbox Live / XSTS / Minecraft 完整认证链...");
    // 3) 走一遍 Xbox Live / XSTS / Minecraft 登录链条，拿到 Minecraft access_token
    let xbox_token = authenticate_with_xbox_live(&client, &refreshed.access_token)
        .await
        .map_err(|_| {
            eprintln!("[正版检测] 步骤3：✗ Xbox Live 认证失败");
            "REFRESH_FAILED".to_string()
        })?;
    eprintln!("[正版检测] 步骤3：✓ Xbox Live 认证成功");

    let xsts_token = get_xsts_token(&client, &xbox_token.token)
        .await
        .map_err(|_| {
            eprintln!("[正版检测] 步骤3：✗ XSTS 认证失败");
            "REFRESH_FAILED".to_string()
        })?;
    eprintln!("[正版检测] 步骤3：✓ XSTS 认证成功");

    let mc_login = authenticate_with_minecraft(
        &client,
        &xsts_token.display_claims.xui[0].uhs,
        &xsts_token.token,
    )
    .await
    .map_err(|_| {
        eprintln!("[正版检测] 步骤3：✗ Minecraft 认证失败");
        "REFRESH_FAILED".to_string()
    })?;
    eprintln!("[正版检测] 步骤3：✓ Minecraft 认证成功，新 Minecraft access_token 长度={}", mc_login.access_token.len());

    // 4) 取得玩家资料（玩家名、皮肤等）
    let mc_profile = get_minecraft_profile(&client, &mc_login.access_token)
        .await
        .map_err(|_| {
            eprintln!("[正版检测] 步骤3：✗ 获取 Minecraft 个人资料失败");
            "REFRESH_FAILED".to_string()
        })?;
    eprintln!("[正版检测] 步骤3：✓ 获取个人资料成功，玩家名={}", mc_profile.name);

    // 5) 把新 token 存回数据库（再次单独开连接，同步块，不跨 await）
    {
        let connection = setup_database().map_err(|e| format!("打开账户数据库失败: {}", e))?;
        save_account_info(
            &connection,
            &mc_profile.name,
            &db_uuid,
            &refreshed.refresh_token,
            &mc_login.access_token,
        )
        .map_err(|e| format!("保存账号信息失败: {}", e))?;
        eprintln!("[正版检测] 步骤3：✓ 新凭据已保存到数据库");
    }

    // 6) 同步下载皮肤（如果需要）
    let _ = download_player_skin(&client, &db_uuid).await;
    eprintln!("[正版检测] 步骤3：✅ 静默刷新账号成功！一切正常");

    Ok(AccountInfo {
        name: mc_profile.name,
        uuid: db_uuid.clone(),
        auth_type: "microsoft".to_string(),
        access_token: mc_login.access_token,
        skin_url: Some(db_uuid),
    })
}

/// 检查数据库中是否存在某个 uuid 的微软账号（有 refresh_token 记录）
/// 用于启动时判断是否需要"试探正版账号是否正常登录"
#[tauri::command]
pub async fn ms_has_account_in_db(uuid: String) -> Result<bool, String> {
    eprintln!("[正版检测] 步骤1：检查数据库中是否存在账号 UUID={}", uuid);
    // 整个函数同步完成（没有 await），SQLite 非 Send 对象不会跨 await，Send 安全
    let connection = setup_database().map_err(|e| format!("打开账户数据库失败: {}", e))?;
    let query = format!(
        "SELECT COUNT(*) AS cnt FROM accounts WHERE uuid = '{}'",
        uuid.replace('\'', "''")
    );
    let mut stmt = connection.prepare(query).map_err(|e| e.to_string())?;
    if let State::Row = stmt.next().map_err(|e| e.to_string())? {
        let cnt: i64 = stmt.read::<i64, _>(0).unwrap_or(0);
        let found = cnt > 0;
        if found {
            eprintln!("[正版检测] 步骤1：✓ 数据库中存在该账号记录 (count={})", cnt);
        } else {
            eprintln!("[正版检测] 步骤1：✗ 数据库中不存在该账号，跳过后续检测");
        }
        Ok(found)
    } else {
        eprintln!("[正版检测] 步骤1：✗ 数据库查询失败，账号不存在");
        Ok(false)
    }
}