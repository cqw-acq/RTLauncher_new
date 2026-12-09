use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use regex::Regex;
use sqlite::State;
use std::fs;

use super::{format_uuid_with_hyphens, format_uuid_without_hyphens};

/// 从本地数据库获取 tid_skin
fn get_tid_skin_from_database(uuid: &str) -> Option<i64> {
    let db_path = format!("{}/accounts.db", crate::auth::config_dir());
    match sqlite::open(&db_path) {
        Ok(conn) => {
            // 尝试带连字符和不带连字符的 UUID
            let uuid_with_hyphens = format_uuid_with_hyphens(uuid);
            let uuid_without_hyphens = format_uuid_without_hyphens(uuid);
            
            // 尝试查询 littleskin_user 表
            for current_uuid in &[uuid, &uuid_with_hyphens, &uuid_without_hyphens] {
                if let Ok(mut stmt) =
                    conn.prepare("SELECT tid_skin FROM littleskin_user WHERE uuid = ?")
                {
                    if let Ok(_) = stmt.bind((1, *current_uuid)) {
                        while let Ok(State::Row) = stmt.next() {
                            if let Ok(tid) = stmt.read::<i64, _>(0) {
                                if tid > 0 {
                                    return Some(tid);
                                }
                            }
                        }
                    }
                }
                
                // 尝试查询 littleskinuser 表（可能是旧表名）
                if let Ok(mut stmt) =
                    conn.prepare("SELECT tid_skin FROM littleskinuser WHERE uuid = ?")
                {
                    if let Ok(_) = stmt.bind((1, *current_uuid)) {
                        while let Ok(State::Row) = stmt.next() {
                            if let Ok(tid) = stmt.read::<i64, _>(0) {
                                if tid > 0 {
                                    return Some(tid);
                                }
                            }
                        }
                    }
                }
            }
            None
        }
        Err(e) => {
            eprintln!("[LittleSkin皮肤] 打开数据库失败: {}", e);
            None
        }
    }
}

/// 从 LittleSkin skinlib 页面 HTML 中提取纹理 URL
fn extract_texture_url_from_html(html: &str) -> Option<String> {
    // 匹配纹理图片的 URL 模式
    if let Ok(texture_re) = Regex::new(
        r#"<img[^>]+src=(['"])(https://textures\.littleskin\.cn/texture/.*?)\1[^>]+class=(['"])skin-preview\2"#,
    ) {
        if let Some(captures) = texture_re.captures(html) {
            return Some(captures[2].to_string());
        }
    }
    
    // 备用模式：查找所有 textures.littleskin.cn 的图片
    if let Ok(fallback_re) = Regex::new(r#"(https://textures\.littleskin\.cn/texture/[^"]+)"#) {
        if let Some(captures) = fallback_re.captures(html) {
            return Some(captures[1].to_string());
        }
    }
    
    None
}

/// 从 textures URL 中提取材质 tid（如 textures.littleskin.cn/texture/12345.png -> 12345）
fn extract_tid_from_texture_url(url: &str) -> Option<i64> {
    // 匹配 /texture/数字.png 或 /raw/数字 等模式
    if let Ok(re) = Regex::new(r#"/(?:texture|raw)/(\d+)(?:\.png)?"#) {
        if let Some(caps) = re.captures(url) {
            if let Some(tid_str) = caps.get(1) {
                return tid_str.as_str().parse::<i64>().ok();
            }
        }
    }
    None
}

/// 将提取到的 tid_skin 保存到数据库（用于后续快速获取皮肤）
fn save_tid_skin_to_database(uuid: &str, tid_skin: i64) {
    let db_path = format!("{}/accounts.db", crate::auth::config_dir());
    if let Ok(conn) = sqlite::open(&db_path) {
        let uuid_with_hyphens = format_uuid_with_hyphens(uuid);
        for current_uuid in &[uuid, &uuid_with_hyphens] {
            let query = "UPDATE littleskin_user SET tid_skin = ? WHERE uuid = ?;";
            if let Ok(mut stmt) = conn.prepare(query) {
                let _ = stmt.bind((1, tid_skin));
                let _ = stmt.bind((2, *current_uuid));
                let _ = stmt.next();
            }
        }
    }
}

/// 从给定的 profile JSON 中下载皮肤
fn download_skin_from_profile_json(
    client: &reqwest::blocking::Client,
    profile_json: &serde_json::Value,
    save_path: &str,
    uuid_for_tid_save: Option<&str>,
) -> Result<(), String> {
    let properties = match profile_json["properties"].as_array() {
        Some(p) => p,
        None => return Err("玩家信息中没有 properties".to_string()),
    };

    let textures_property = match properties
        .iter()
        .find(|p| p["name"].as_str() == Some("textures"))
    {
        Some(t) => t,
        None => return Err("没有找到 textures 属性（玩家可能未设置皮肤）".to_string()),
    };

    let textures_base64 = match textures_property["value"].as_str() {
        Some(v) => v,
        None => return Err("textures 值不是字符串".to_string()),
    };

    let decoded = BASE64
        .decode(textures_base64)
        .map_err(|e| format!("base64 解码失败: {}", e))?;

    let textures_json: serde_json::Value =
        serde_json::from_slice(&decoded).map_err(|e| format!("解析 textures JSON 失败: {}", e))?;

    let skin_url = match textures_json["textures"]["SKIN"]["url"].as_str() {
        Some(url) => url.to_string(),
        None => return Err("没有找到皮肤 URL（玩家可能使用默认皮肤）".to_string()),
    };

    // 如果有 UUID，尝试从 skin_url 提取 tid 并保存到数据库（供后续使用 raw API）
    if let Some(uuid) = uuid_for_tid_save {
        if let Some(tid) = extract_tid_from_texture_url(&skin_url) {
            eprintln!(
                "[LittleSkin皮肤] 从 textures URL 提取到 tid_skin: {}, 保存到数据库",
                tid
            );
            save_tid_skin_to_database(uuid, tid);
        }
    }

    // 优先尝试用 raw/<tid> 方式下载（如果能提取到 tid，参考 Blessing Skin 官方文档）
    if let Some(tid) = extract_tid_from_texture_url(&skin_url) {
        let raw_url = format!("https://littleskin.cn/raw/{}", tid);
        eprintln!(
            "[LittleSkin皮肤] textures URL 提取到 tid，优先使用 raw API: {}",
            raw_url
        );
        if let Ok(raw_resp) = client.get(&raw_url).send() {
            if raw_resp.status().is_success() {
                if let Ok(raw_bytes) = raw_resp.bytes() {
                    if raw_bytes.len() >= 8 && raw_bytes.starts_with(&[137, 80, 78, 71]) {
                        fs::write(save_path, raw_bytes)
                            .map_err(|e| format!("保存皮肤文件失败: {}", e))?;
                        return Ok(());
                    }
                }
            }
        }
        eprintln!("[LittleSkin皮肤] raw API 尝试失败，回退到 textures URL 下载");
    }

    let skin_response = client
        .get(&skin_url)
        .send()
        .map_err(|e| format!("下载皮肤失败: {}", e))?;

    if !skin_response.status().is_success() {
        return Err(format!("下载皮肤失败 (HTTP {})", skin_response.status()));
    }

    let skin_bytes = skin_response
        .bytes()
        .map_err(|e| format!("读取皮肤数据失败: {}", e))?;

    fs::write(save_path, skin_bytes).map_err(|e| format!("保存皮肤文件失败: {}", e))?;

    Ok(())
}

/// 通用皮肤下载函数（可用于 Microsoft、LittleSkin、第三方 Yggdrasil）
/// 从指定的 sessionserver URL 获取 textures 并下载皮肤 PNG 到 ./RTL/config/skins/{uuid}.png
///
/// 兼容处理：
///   - 尝试带连字符的 UUID（xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx）
///   - 尝试无连字符的 UUID（32 字符）
///   - 如果 profile 返回的 id 字段与输入不同，优先使用返回的 id 保存
///   - 对于 LittleSkin，增加 sessionserver 路径变体（/sessionserver/session/minecraft/profile/...）
pub fn download_skin_blocking(
    uuid: &str,
    sessionserver_base: &str,
    save_tid_uuid: Option<&str>,
) -> Result<(), String> {
    let profile_dir = format!("{}/skins", crate::auth::config_dir());
    fs::create_dir_all(&profile_dir).map_err(|e| format!("创建皮肤目录失败: {}", e))?;

    let client = reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .danger_accept_invalid_certs(true) // 临时解决证书问题
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new());

    let base = sessionserver_base.trim_end_matches('/');
    let uuid_with_hyphens = format_uuid_with_hyphens(uuid);
    let uuid_without_hyphens = format_uuid_without_hyphens(uuid);

    // 尝试多个 URL：标准路径 + Blessing Skin 常见的 /sessionserver/ 前缀变体
    let mut urls = Vec::new();
    for uid in &[&uuid_with_hyphens, &uuid_without_hyphens] {
        urls.push(format!("{}/session/minecraft/profile/{}", base, uid));
        urls.push(format!(
            "{}/sessionserver/session/minecraft/profile/{}",
            base, uid
        ));
    }

    let mut last_error: Option<String> = None;
    let mut profile_json_result: Option<serde_json::Value> = None;

    for url in &urls {
        eprintln!("[通用皮肤下载] 尝试 URL: {}", url);
        match client.get(url).send() {
            Ok(response) => {
                if !response.status().is_success() {
                    last_error = Some(format!("获取玩家信息失败 (HTTP {})", response.status()));
                    continue;
                }
                match response.json::<serde_json::Value>() {
                    Ok(json) => {
                        profile_json_result = Some(json);
                        break;
                    }
                    Err(e) => {
                        last_error = Some(format!("解析玩家信息 JSON 失败: {}", e));
                    }
                }
            }
            Err(e) => {
                last_error = Some(format!("请求玩家信息失败: {}", e));
            }
        }
    }

    let profile_json = match profile_json_result {
        Some(j) => j,
        None => return Err(last_error.unwrap_or_else(|| "无法获取玩家信息".to_string())),
    };

    // 从返回的 profile 中获取 id，优先使用返回的 id 保存
    let saved_uuid = profile_json["id"]
        .as_str()
        .map(|id| format_uuid_with_hyphens(id))
        .unwrap_or_else(|| uuid_with_hyphens.clone());

    let skin_path = format!("{}/{}.png", profile_dir, saved_uuid);

    // 用于保存 tid 的 UUID（优先使用传入的 save_tid_uuid，否则用 saved_uuid）
    let tid_save_uuid = save_tid_uuid.unwrap_or(&saved_uuid);

    // 从 textures 下载皮肤
    match download_skin_from_profile_json(&client, &profile_json, &skin_path, Some(tid_save_uuid)) {
        Ok(()) => Ok(()),
        Err(e) => {
            // 如果失败，同时尝试使用输入的 uuid 保存（某些情况可能保存路径不一致）
            let alt_path = format!("{}/{}.png", profile_dir, uuid_with_hyphens);
            if alt_path != skin_path {
                if let Ok(()) = download_skin_from_profile_json(
                    &client,
                    &profile_json,
                    &alt_path,
                    Some(tid_save_uuid),
                ) {
                    return Ok(());
                }
            }
            Err(e)
        }
    }
}

/// 判断一个字符串是否是玩家名（不是 UUID，不是纯数字 TID）
/// 玩家名规则：长度 3-16，仅含字母、数字、下划线
fn is_minecraft_player_name(s: &str) -> bool {
    s.len() >= 3 && s.len() <= 16 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 判断一个字符串是否是 TID（纯数字）
fn is_tid(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// 判断一个字符串是否是 UUID 格式（带或不带连字符）
fn is_uuid_format(s: &str) -> bool {
    let clean: String = s.chars().filter(|c| c.is_alphanumeric()).collect();
    clean.len() == 32
}

/// 构造带/不带连字符的 UUID 候选列表
fn uuid_candidates(uuid: &str) -> Vec<String> {
    let with_hyphens = format_uuid_with_hyphens(uuid);
    let without_hyphens = format_uuid_without_hyphens(uuid);
    let mut v = Vec::new();
    v.push(uuid.to_string());
    if uuid != with_hyphens {
        v.push(with_hyphens);
    }
    if uuid != without_hyphens {
        v.push(without_hyphens);
    }
    v.dedup();
    v
}

/// 通过 raw/<name_or_tid> 或 skin/<name>.png 等方式尝试下载皮肤（按图片方式处理）
fn try_download_direct(
    client: &reqwest::blocking::Client,
    url: &str,
    save_path: &str,
) -> Result<(), String> {
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("请求失败: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().map_err(|e| format!("读取数据失败: {}", e))?;
    if bytes.len() < 8 || !bytes.starts_with(&[137, 80, 78, 71]) {
        return Err("响应不是有效的 PNG".to_string());
    }
    fs::write(save_path, bytes).map_err(|e| format!("保存文件失败: {}", e))?;
    Ok(())
}

/// 通过玩家名下载皮肤（参考 Blessing Skin 官方文档：raw/<玩家名> 是官方推荐的获取完整皮肤方式）
fn download_skin_by_player_name(
    client: &reqwest::blocking::Client,
    player_name: &str,
    save_path: &str,
) -> Result<(), String> {
    // 优先 raw API（官方推荐用于 3D 展示的完整皮肤）
    let raw_url = format!("https://littleskin.cn/raw/{}", player_name);
    eprintln!("[LittleSkin皮肤] 通过玩家名使用 raw API: {}", raw_url);
    match try_download_direct(client, &raw_url, save_path) {
        Ok(()) => return Ok(()),
        Err(e) => eprintln!("[LittleSkin皮肤] raw/{} 失败: {}", player_name, e),
    }
    // 回退: /skin/{name}.png
    let skin_url = format!("https://littleskin.cn/skin/{}.png", player_name);
    eprintln!("[LittleSkin皮肤] 回退使用 skin API: {}", skin_url);
    try_download_direct(client, &skin_url, save_path)
}

/// 通过 TID（材质ID）下载皮肤（参考 Blessing Skin 官方文档：raw/<tid>）
fn download_skin_by_tid(
    client: &reqwest::blocking::Client,
    tid: i64,
    save_path: &str,
) -> Result<(), String> {
    let raw_url = format!("https://littleskin.cn/raw/{}", tid);
    eprintln!("[LittleSkin皮肤] 通过 tid 使用 raw API: {}", raw_url);
    match try_download_direct(client, &raw_url, save_path) {
        Ok(()) => return Ok(()),
        Err(e) => eprintln!("[LittleSkin皮肤] raw/{} 失败: {}", tid, e),
    }
    // 回退: /texture/{tid}.png
    let texture_url = format!("https://littleskin.cn/texture/{}.png", tid);
    eprintln!("[LittleSkin皮肤] 回退使用 texture API: {}", texture_url);
    try_download_direct(client, &texture_url, save_path)
}

/// 专门的 LittleSkin 皮肤下载（因为它可能有特殊的 API 行为）
/// 支持传入可选的 player_name，当传入玩家名时优先通过玩家名方式获取（成功率更高）
pub fn download_littleskin_skin_internal(
    uuid: &str,
    player_name: Option<&str>,
) -> Result<(), String> {
    let littleskin_base = "https://littleskin.cn/api/yggdrasil";
    let cleaned_uuid = format_uuid_with_hyphens(uuid);
    let profile_dir = format!("{}/skins", crate::auth::config_dir());
    fs::create_dir_all(&profile_dir).map_err(|e| format!("创建皮肤目录失败: {}", e))?;
    let save_path = format!("{}/{}.png", profile_dir, cleaned_uuid);

    let client = reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(15))
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new());

    // ---------------------------------------------------------------
    // 情况 A：如果传入的本身就是 TID 或 玩家名（不是 UUID）
    // ---------------------------------------------------------------
    if is_tid(uuid) {
        let tid: i64 = uuid.parse().unwrap();
        eprintln!("[LittleSkin皮肤] 传入值是 TID: {}", tid);
        return download_skin_by_tid(&client, tid, &save_path)
            .map_err(|e| format!("TID方式下载失败: {}", e));
    }
    if is_minecraft_player_name(uuid) {
        eprintln!("[LittleSkin皮肤] 传入值是玩家名: {}", uuid);
        return download_skin_by_player_name(&client, uuid, &save_path)
            .map_err(|e| format!("玩家名方式下载失败: {}", e));
    }

    // ---------------------------------------------------------------
    // 情况 B：传入的是 UUID
    // ---------------------------------------------------------------
    eprintln!(
        "[LittleSkin皮肤] 传入值是 UUID: {}, player_name={:?}",
        cleaned_uuid, player_name
    );

    // 步骤 1：从本地数据库获取 tid_skin（最高优先级）
    for u in &uuid_candidates(uuid) {
        if let Some(tid_skin) = get_tid_skin_from_database(u) {
            eprintln!("[LittleSkin皮肤] 从本地数据库获取到 tid_skin: {}", tid_skin);
            if download_skin_by_tid(&client, tid_skin, &save_path).is_ok() {
                return Ok(());
            }
            break;
        }
    }

    // 步骤 2：如果有玩家名，优先通过玩家名方式获取（成功率最高）
    if let Some(name) = player_name {
        if is_minecraft_player_name(name) {
            eprintln!("[LittleSkin皮肤] 使用传入的玩家名 {} 获取皮肤", name);
            if download_skin_by_player_name(&client, name, &save_path).is_ok() {
                return Ok(());
            }
        }
    }

    // 步骤 3：尝试 LittleSkin 的 sessionserver（标准 Yggdrasil 方式，可以从 textures URL 反提取 tid 保存）
    let mut sessionserver_ok = false;
    for u in &uuid_candidates(uuid) {
        match download_skin_blocking(u, littleskin_base, Some(&cleaned_uuid)) {
            Ok(()) => {
                eprintln!("[LittleSkin皮肤] 从 sessionserver 获取皮肤成功: {}", u);
                sessionserver_ok = true;
                break;
            }
            Err(e) => {
                eprintln!("[LittleSkin皮肤] sessionserver 方式失败 ({}): {}", u, e);
            }
        }
    }
    if sessionserver_ok {
        // 下载成功，检查文件是否在（因为 download_skin_blocking 可能用返回的 id 保存）
        for cand in &uuid_candidates(uuid) {
            let p = format!("{}/{}.png", profile_dir, cand);
            if std::path::Path::new(&p).exists() {
                if cand != &cleaned_uuid {
                    // 如果保存在不同路径，拷贝一份到 cleaned_uuid
                    let _ = fs::copy(&p, &save_path);
                }
                return Ok(());
            }
        }
    }

    // 步骤 4：Fallback：Crafatar 格式（非玩家名/非TID时才尝试，避免把UUID当玩家名）
    let uuid_no_hyphens = format_uuid_without_hyphens(uuid);
    let crafatar_urls = vec![
        format!(
            "https://littleskin.cn/cravatar/skins/{}.png",
            uuid_no_hyphens
        ),
        format!("https://littleskin.cn/cravatar/skins/{}.png", cleaned_uuid),
    ];
    for url in &crafatar_urls {
        eprintln!("[LittleSkin皮肤] 尝试 Crafatar: {}", url);
        if try_download_direct(&client, url, &save_path).is_ok() {
            eprintln!("[LittleSkin皮肤] Crafatar 方式成功");
            return Ok(());
        }
    }

    // 步骤 5：Fallback：如果 player_name 没传，尝试通过 API 用 UUID 反查玩家名，再通过玩家名获取
    // Blessing Skin /api/user ？ 实际很多 Blessing Skin 实例支持 /api/player?uuid=xxx 或 /player
    // 这里尝试用 /api/player/uuid 两种常见路径
    if player_name.is_none() {
        eprintln!("[LittleSkin皮肤] 尝试用 UUID 反查玩家信息");
        let player_api_urls = vec![
            format!("https://littleskin.cn/api/player/{}", uuid_no_hyphens),
            format!("https://littleskin.cn/api/player/{}", cleaned_uuid),
            format!("https://littleskin.cn/player/{}", uuid_no_hyphens),
            format!("https://littleskin.cn/player/{}", cleaned_uuid),
        ];
        for url in &player_api_urls {
            eprintln!("[LittleSkin皮肤] 尝试玩家信息 API: {}", url);
            if let Ok(resp) = client.get(url).send() {
                if resp.status().is_success() {
                    // 先尝试按 JSON 解析
                    if let Ok(json) = resp.json::<serde_json::Value>() {
                        // 常见字段: name / player_name / username
                        let extracted_name = json["name"]
                            .as_str()
                            .or_else(|| json["player_name"].as_str())
                            .or_else(|| json["username"].as_str())
                            .or_else(|| json["data"]["name"].as_str())
                            .or_else(|| json["player"]["name"].as_str());
                        if let Some(n) = extracted_name {
                            if is_minecraft_player_name(n) {
                                eprintln!("[LittleSkin皮肤] 反查到玩家名: {}, 尝试下载", n);
                                if download_skin_by_player_name(&client, n, &save_path).is_ok() {
                                    return Ok(());
                                }
                            }
                        }
                        // 尝试从 JSON 中直接取 tid_skin
                        let tid_extracted = json["tid_skin"]
                            .as_i64()
                            .or_else(|| json["skin_tid"].as_i64())
                            .or_else(|| json["data"]["tid_skin"].as_i64());
                        if let Some(tid) = tid_extracted {
                            eprintln!("[LittleSkin皮肤] 从 JSON 中提取到 tid_skin: {}", tid);
                            save_tid_skin_to_database(&cleaned_uuid, tid);
                            if download_skin_by_tid(&client, tid, &save_path).is_ok() {
                                return Ok(());
                            }
                        }
                        // 尝试 textures 字段
                        if let Some(skin_url) =
                            json.get("skin").and_then(|v| v.as_str()).or_else(|| {
                                json.get("textures")
                                    .and_then(|v| v.get("SKIN"))
                                    .and_then(|v| v.get("url"))
                                    .and_then(|v| v.as_str())
                            })
                        {
                            if let Some(tid) = extract_tid_from_texture_url(skin_url) {
                                eprintln!("[LittleSkin皮肤] 从 skin URL 提取 tid: {}", tid);
                                save_tid_skin_to_database(&cleaned_uuid, tid);
                                if download_skin_by_tid(&client, tid, &save_path).is_ok() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let msg = format!("无法从 LittleSkin 获取皮肤 (UUID: {})", cleaned_uuid);
    eprintln!("[LittleSkin皮肤] {}", msg);
    Err(msg)
}

/// 专门的 LittleSkin 皮肤下载（兼容旧接口，无 player_name 参数）
pub fn download_littleskin_skin(uuid: &str) -> Result<(), String> {
    download_littleskin_skin_internal(uuid, None)
}

/// 专门的 LittleSkin 皮肤下载（带 player_name 参数，推荐新代码使用）
pub fn download_littleskin_skin_with_name(uuid: &str, player_name: &str) -> Result<(), String> {
    download_littleskin_skin_internal(uuid, Some(player_name))
}
