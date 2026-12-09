use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::sleep;

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct DeviceCodeResponse {
    pub(super) device_code: String,
    pub(super) user_code: String,
    pub(super) verification_uri: String,
    pub(super) expires_in: u64,
    pub(super) interval: u64,
    message: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct TokenResponse {
    token_type: String,
    pub(super) access_token: String,
    pub(super) refresh_token: String,
    expires_in: u64,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct XboxLiveTokenResponse {
    #[serde(rename = "Token")]
    pub(super) token: String,
    #[serde(rename = "DisplayClaims")]
    pub(super) display_claims: DisplayClaims,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct DisplayClaims {
    pub(super) xui: Vec<Xui>,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct Xui {
    pub(super) uhs: String,
}

#[derive(Serialize, Deserialize, Debug)]
struct XSTSErrorResponse {
    #[serde(rename = "XErr")]
    x_err: Option<u64>,
    #[serde(rename = "Message")]
    message: Option<String>,
    #[serde(rename = "Redirect")]
    redirect: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct MinecraftLoginResponse {
    username: String,
    pub(super) access_token: String,
    token_type: String,
    expires_in: u64,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct MinecraftProfileResponse {
    pub(super) id: String,
    pub(super) name: String,
}

pub(super) async fn get_device_code(
    client: &Client,
    client_id: &str,
) -> Result<DeviceCodeResponse, Box<dyn std::error::Error>> {
    let params = [
        ("client_id", client_id),
        ("scope", "XboxLive.signin offline_access"),
    ];
    let response = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&params)
        .send()
        .await?
        .json::<DeviceCodeResponse>()
        .await?;
    Ok(response)
}

pub(super) async fn poll_for_token(
    client: &Client,
    client_id: &str,
    device_code: &str,
    interval: u64,
) -> Result<TokenResponse, Box<dyn std::error::Error>> {
    loop {
        let params = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", client_id),
            ("device_code", device_code),
        ];
        let response = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&params)
            .send()
            .await?;
        if response.status().is_success() {
            return Ok(response.json::<TokenResponse>().await?);
        }
        sleep(Duration::from_secs(interval)).await;
    }
}

pub(super) async fn authenticate_with_xbox_live(
    client: &Client,
    access_token: &str,
) -> Result<XboxLiveTokenResponse, Box<dyn std::error::Error>> {
    let body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={}", access_token)
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let response = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&body)
        .send()
        .await?
        .json::<XboxLiveTokenResponse>()
        .await?;
    Ok(response)
}

pub(super) async fn get_xsts_token(
    client: &Client,
    xbox_token: &str,
) -> Result<XboxLiveTokenResponse, Box<dyn std::error::Error>> {
    let body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbox_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let resp = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        // 尝试解析 XSTS 错误响应
        let xsts_err_msg = if let Ok(err_resp) = serde_json::from_str::<XSTSErrorResponse>(&text) {
            match err_resp.x_err {
                Some(2148916233) => {
                    "该 Microsoft 账户未关联 Xbox 账户，请先前往 xbox.com 注册".to_string()
                }
                Some(2148916235) => "您所在地区不支持 Xbox Live，无法使用正版登录".to_string(),
                Some(2148916236) | Some(2148916237) => "需要在 Xbox 官网完成成人验证".to_string(),
                Some(2148916238) => "未成年账户需要家长在 Microsoft Family 中审批".to_string(),
                Some(code) => format!("XSTS 错误码: {}", code),
                None => err_resp
                    .message
                    .unwrap_or_else(|| format!("HTTP {}: {}", status, text)),
            }
        } else if text.is_empty() {
            format!(
                "XSTS 服务器返回 HTTP {} 且响应体为空，可能是账户权限问题",
                status
            )
        } else {
            format!("HTTP {}: {}", status, text)
        };
        return Err(xsts_err_msg.into());
    }
    let response = serde_json::from_str::<XboxLiveTokenResponse>(&text)
        .map_err(|e| format!("解析 XSTS 响应失败: {} (响应: {})", e, text))?;
    Ok(response)
}

pub(super) async fn authenticate_with_minecraft(
    client: &Client,
    user_hash: &str,
    xsts_token: &str,
) -> Result<MinecraftLoginResponse, Box<dyn std::error::Error>> {
    let body = serde_json::json!({
        "identityToken": format!("XBL3.0 x={};{}", user_hash, xsts_token)
    });
    let response = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&body)
        .send()
        .await?
        .json::<MinecraftLoginResponse>()
        .await?;
    Ok(response)
}

pub(super) async fn check_mc_purchase(
    client: &Client,
    access_token: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = client
        .get("https://api.minecraftservices.com/entitlements/mcstore")
        .bearer_auth(access_token)
        .send()
        .await?;
    if response.status().is_success() {
        let json: serde_json::Value = response.json().await?;
        let items = json.get("items").and_then(|v| v.as_array());
        if items.is_none() || items.unwrap().is_empty() {
            return Ok("您还没有购买mc，请购买后再登录游玩".to_string());
        }
    }
    Ok("您已购买Minecraft".to_string())
}

pub(super) async fn get_minecraft_profile(
    client: &Client,
    access_token: &str,
) -> Result<MinecraftProfileResponse, Box<dyn std::error::Error>> {
    let response = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(access_token)
        .send()
        .await?
        .json::<MinecraftProfileResponse>()
        .await?;
    Ok(response)
}

pub(super) async fn refresh_access_token(
    client: &Client,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, Box<dyn std::error::Error>> {
    let params = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh_token),
    ];
    let response = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
        .form(&params)
        .send()
        .await?
        .json::<TokenResponse>()
        .await?;
    Ok(response)
}
