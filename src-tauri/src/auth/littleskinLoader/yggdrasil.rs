//! Yggdrasil 用户名/密码登录方式（PCL2 风格，无需浏览器）

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlite::Connection;
use std::collections::HashMap;
use std::time::Duration;

use super::db::{ensure_tables, upsert_player};
use super::util::{check_network_connection, format_uuid, uuid_v4};

#[derive(Debug, Serialize, Deserialize)]
struct YggdrasilAuthenticateRequest {
    agent: YggdrasilAgent,
    username: String,
    password: String,
    client_token: Option<String>,
    request_user: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct YggdrasilAgent {
    name: String,
    version: i32,
}

#[derive(Debug, Serialize, Deserialize)]
struct YggdrasilAvailableProfile {
    id: String,
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct YggdrasilSelectedProfile {
    id: String,
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct YggdrasilUser {
    id: String,
    username: Option<String>,
    properties: Option<Vec<HashMap<String, String>>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct YggdrasilAuthenticateResponse {
    accessToken: String,
    clientToken: String,
    #[serde(rename = "availableProfiles")]
    available_profiles: Vec<YggdrasilAvailableProfile>,
    #[serde(rename = "selectedProfile")]
    selected_profile: Option<YggdrasilSelectedProfile>,
    user: Option<YggdrasilUser>,
}

/// 返回给前端的结构化账户信息
#[derive(Debug, Serialize, Deserialize)]
pub struct LittleSkinAccountResult {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub skin_url: Option<String>,
}

/// Yggdrasil 认证端点 (LittleSkin)
const YGGDRASIL_AUTH_BASE: &str = "https://littleskin.cn/api/yggdrasil";

/// 使用 LittleSkin 用户名/密码登录
///
/// # Arguments
/// * `username` - LittleSkin 账号（邮箱或用户名）
/// * `password` - LittleSkin 账号密码
///
/// # Returns
/// 玩家信息列表（一个 LittleSkin 账号可能关联多个玩家角色）
pub fn authenticate_with_credentials(
    username: &str,
    password: &str,
) -> Result<Vec<LittleSkinAccountResult>, String> {
    check_network_connection().map_err(|_| "网络连接异常，请检查网络".to_string())?;

    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("RTLauncher/1.0")
        .build()
        .map_err(|e| e.to_string())?;

    // 生成随机 client_token
    let client_token = format!("rtl-{}", uuid_v4());

    // 构造 Yggdrasil authenticate 请求
    let body = json!({
        "agent": { "name": "Minecraft", "version": 1 },
        "username": username,
        "password": password,
        "clientToken": client_token,
        "requestUser": true,
    });

    let auth_url = format!("{}/authserver/authenticate", YGGDRASIL_AUTH_BASE);
    let response = client
        .post(&auth_url)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .map_err(|e| format!("登录请求失败: {}", e))?;

    let status = response.status();
    let response_text = response.text().map_err(|e| e.to_string())?;

    if !status.is_success() {
        // 尝试解析错误信息
        let err: Result<Value, _> = serde_json::from_str(&response_text);
        let msg = match err {
            Ok(v) => v
                .get("errorMessage")
                .and_then(|m| m.as_str())
                .or_else(|| v.get("error").and_then(|e| e.as_str()))
                .unwrap_or("账号或密码错误")
                .to_string(),
            Err(_) => format!("认证失败 (HTTP {})", status),
        };
        return Err(msg);
    }

    let parsed: YggdrasilAuthenticateResponse =
        serde_json::from_str(&response_text).map_err(|e| format!("响应解析失败: {}", e))?;

    // 构建返回结果：每个 available profile 对应一条账户
    let mut results: Vec<LittleSkinAccountResult> = Vec::new();

    if parsed.available_profiles.is_empty() {
        // 如果没有可用角色，使用 selectedProfile 或 user 信息
        if let Some(sp) = &parsed.selected_profile {
            let formatted_uuid = format_uuid(&sp.id);
            if let Err(e) =
                crate::auth::official::download_littleskin_skin_with_name(&formatted_uuid, &sp.name)
            {
                eprintln!(
                    "[LittleSkin登录] 角色 {} 皮肤下载失败（非致命）: {}",
                    sp.name, e
                );
            }
            results.push(LittleSkinAccountResult {
                name: sp.name.clone(),
                uuid: formatted_uuid.clone(),
                access_token: parsed.accessToken.clone(),
                skin_url: Some(formatted_uuid),
            });
        } else if let Some(user) = &parsed.user {
            let formatted_uuid = format_uuid(&user.id);
            let uname = user
                .username
                .clone()
                .unwrap_or_else(|| "Player".to_string());
            if let Err(e) =
                crate::auth::official::download_littleskin_skin_with_name(&formatted_uuid, &uname)
            {
                eprintln!("[LittleSkin登录] 用户皮肤下载失败（非致命）: {}", e);
            }
            results.push(LittleSkinAccountResult {
                name: uname,
                uuid: formatted_uuid.clone(),
                access_token: parsed.accessToken.clone(),
                skin_url: Some(formatted_uuid),
            });
        } else {
            return Err("账户未创建玩家角色，请先在 LittleSkin 创建角色".to_string());
        }
    } else {
        for profile in &parsed.available_profiles {
            let formatted_uuid = format_uuid(&profile.id);
            if let Err(e) = crate::auth::official::download_littleskin_skin_with_name(
                &formatted_uuid,
                &profile.name,
            ) {
                eprintln!(
                    "[LittleSkin登录] 角色 {} 皮肤下载失败（非致命）: {}",
                    profile.name, e
                );
            }
            results.push(LittleSkinAccountResult {
                name: profile.name.clone(),
                uuid: formatted_uuid.clone(),
                access_token: parsed.accessToken.clone(),
                skin_url: Some(formatted_uuid),
            });
        }
    }

    if results.is_empty() {
        return Err("未能获取玩家信息".to_string());
    }

    // 保存到数据库（多账户支持）
    let conn = Connection::open(crate::auth::db_path()).map_err(|e| e.to_string())?;
    ensure_tables(&conn)?;
    for r in &results {
        upsert_player(&conn, &r.uuid, &r.name, &r.access_token, None, None)?;
    }

    Ok(results)
}
