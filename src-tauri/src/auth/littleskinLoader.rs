//! LittleSkin 账户管理
//!
//! 提供两种登录方式：
//!   1. OAuth 方式（原有的，通过浏览器跳转授权）
//!   2. Yggdrasil 用户名/密码登录（PCL2 风格，无需浏览器）
//!
//! 数据库中每个 UUID 只存一条记录，支持多账户。

mod callback;
mod db;
mod util;
mod yggdrasil;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlite::Connection;
use std::collections::HashMap;
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use callback::run_callback_listener;
use db::{ensure_tables, upsert_player};
use util::{check_network_connection, format_uuid};

pub use yggdrasil::{authenticate_with_credentials, LittleSkinAccountResult};

const OAUTH_TIMEOUT: Duration = Duration::from_secs(180);

/// 单个回调连接从 accept 到读完整请求头的期限。
///
/// 真实回调在环回地址上毫秒级就发完了；会拖过这个时间的只有浏览器的
/// 空闲预连接、本机其他程序探测端口，丢弃它们才能让后面的真实回调
/// 立刻被 accept 到 (PR #105 cqw-acq nit 1)。
const CALLBACK_HEADER_TIMEOUT: Duration = Duration::from_secs(3);

// ---------------------------------------------------------------------------
// 数据结构
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
    token_type: String,
}

// ---------------------------------------------------------------------------
// OAuth 登录方式（保留，与原实现一致）
// ---------------------------------------------------------------------------
static LOGIN_CANCELLED: AtomicBool = AtomicBool::new(false);

/// 生成 OAuth state（防登录 CSRF）
fn generate_oauth_state() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let mut out = String::new();
    for _ in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(std::process::id() as u64);
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        out.push_str(&format!("{:016x}", hasher.finish()));
    }
    out
}

pub fn request_cancel() {
    LOGIN_CANCELLED.store(true, Ordering::SeqCst);
}

struct LittleSkinClient {
    client: Client,
    redirect_uri: String,
    client_id: String,
    client_secret: String,
}

impl LittleSkinClient {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| Client::new()),
            redirect_uri: "http://localhost:40323".to_string(),
            client_id: "1340".to_string(),
            client_secret: "vF9bybNWzp3AzSrICE6pZMrMzZgEKJtdf8HTz9Ep".to_string(),
        }
    }

    pub fn authenticate_and_return(&mut self) -> Result<super::AccountInfo, String> {
        // 用户可能已经取消
        let probe = check_network_connection();
        if LOGIN_CANCELLED.load(Ordering::SeqCst) {
            return Err("[CANCELLED] 已取消 LittleSkin 登录".to_string());
        }
        probe?;

        let expected_state = generate_oauth_state();
        let authorize_url = format!(
            "https://littleskin.cn/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&scope=Player.ReadWrite&state={}",
            self.client_id, self.redirect_uri, expected_state
        );

        let bind_address = self.redirect_uri.replace("http://", "");

        // 绑定端口失败时不打开浏览器
        let listener = TcpListener::bind(&bind_address).map_err(|e| {
            let hint = match e.kind() {
                std::io::ErrorKind::AddrInUse => "端口被占用",
                std::io::ErrorKind::PermissionDenied => "没有权限绑定该端口",
                _ => "绑定失败",
            };
            format!("无法绑定本地回调端口 {}（{}）：{}", bind_address, hint, e)
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("无法将回调端口设为非阻塞模式: {}", e))?;

        // 绑定成功后再检查一次取消，避免取消后还弹浏览器
        if LOGIN_CANCELLED.load(Ordering::SeqCst) {
            return Err("[CANCELLED] 已取消 LittleSkin 登录".to_string());
        }

        // 最后打开浏览器
        let _ = webbrowser::open(&authorize_url);

        let (code_tx, code_rx) = mpsc::channel::<String>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);
        let start_time = Instant::now();

        let expected_state_for_thread = expected_state.clone();

        let handle = thread::spawn(move || {
            run_callback_listener(
                listener,
                &expected_state_for_thread,
                &code_tx,
                &stop_clone,
                CALLBACK_HEADER_TIMEOUT,
            );
        });

        loop {
            if LOGIN_CANCELLED.load(Ordering::SeqCst) {
                stop.store(true, Ordering::SeqCst);
                let _ = handle.join();
                return Err("[CANCELLED] 已取消 LittleSkin 登录".to_string());
            }
            match code_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(code) => {
                    // 用户在浏览器里拒绝了授权
                    if let Some(msg) = code.strip_prefix("__error__:") {
                        return Err(format!("LittleSkin 授权失败：{}", msg));
                    }
                    stop.store(true, Ordering::SeqCst);
                    let _ = handle.join();

                    // 更换 token 期间用户可能已经取消登录 (PR #105 CodeRabbit #5)
                    let token_response = match self.request_token(&code) {
                        Ok(r) => r,
                        Err(e) => {
                            if LOGIN_CANCELLED.load(Ordering::SeqCst) {
                                return Err("[CANCELLED] 已取消 LittleSkin 登录".to_string());
                            }
                            return Err(e);
                        }
                    };
                    let player_info = self.get_player_info(&token_response.access_token);
                    if LOGIN_CANCELLED.load(Ordering::SeqCst) {
                        return Err("[CANCELLED] 已取消 LittleSkin 登录".to_string());
                    }

                    let player_data: Value = serde_json::from_str(&player_info).unwrap_or(Value::Null);

                    let conn = Connection::open(super::db_path()).map_err(|e| e.to_string())?;
                    let _ = conn.execute("PRAGMA busy_timeout = 5000;");
                    ensure_tables(&conn)?;

                    if let Some(players) = player_data.as_array() {
                        if let Some(first) = players.first() {
                            let name = first
                                .get("name")
                                .and_then(|n| n.as_str())
                                .unwrap_or("Unknown")
                                .to_string();
                            let raw_uuid = first
                                .get("uuid")
                                .and_then(|u| u.as_str())
                                .unwrap_or("")
                                .to_string();
                            let uuid = format_uuid(&raw_uuid);
                            let tid_skin = first.get("tid_skin").and_then(|t| t.as_i64());

                            eprintln!(
                                "[LittleSkin OAuth] 玩家信息: name={}, raw_uuid={}, formatted_uuid={}",
                                name, raw_uuid, uuid
                            );

                            // 下载真实皮肤 PNG 到本地 (供 3D 展示)
                            if let Err(e) =
                                crate::auth::official::download_littleskin_skin_with_name(&uuid, &name)
                            {
                                eprintln!("[LittleSkin OAuth] 皮肤下载失败（非致命）: {}", e);
                            }

                            // 下载皮肤期间用户可能已经取消登录，此时不应该再写库，
                            // 否则前端会把「已取消」当成登录成功并选中这个账户
                            // (PR #105 CodeRabbit outside-diff)
                            if LOGIN_CANCELLED.load(Ordering::SeqCst) {
                                return Err("[CANCELLED] 已取消 LittleSkin 登录".to_string());
                            }

                            upsert_player(
                                &conn,
                                &uuid,
                                &name,
                                &token_response.access_token,
                                Some(&token_response.refresh_token),
                                tid_skin,
                            )?;

                            return Ok(super::AccountInfo {
                                name,
                                uuid: uuid.clone(),
                                auth_type: "littleskin".to_string(),
                                access_token: token_response.access_token,
                                skin_url: Some(uuid),
                            });
                        }
                    }
                    return Err("未找到有效的玩家信息".to_string());
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // 这 200ms 内没有 code
                    if start_time.elapsed() >= OAUTH_TIMEOUT {
                        stop.store(true, Ordering::SeqCst);
                        let _ = handle.join();
                        return Err(format!(
                            "登录超时：{} 秒内未完成浏览器授权，请重试",
                            OAUTH_TIMEOUT.as_secs()
                        ));
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = handle.join();
                    return Err("回调监听已停止，请重试".to_string());
                }
            }
        }
    }

    fn request_token(&self, code: &str) -> Result<TokenResponse, String> {
        let mut params = HashMap::new();
        params.insert("grant_type".to_string(), "authorization_code".to_string());
        params.insert("client_id".to_string(), self.client_id.clone());
        params.insert("client_secret".to_string(), self.client_secret.clone());
        params.insert("redirect_uri".to_string(), self.redirect_uri.clone());
        params.insert("code".to_string(), code.to_string());

        let response = self
            .client
            .post("https://littleskin.cn/oauth/token")
            .timeout(Duration::from_secs(10))
            .form(&params)
            .send()
            .map_err(|e| e.to_string())?;

        if response.status().is_success() {
            let response_text = response.text().map_err(|e| e.to_string())?;
            let token_response: TokenResponse =
                serde_json::from_str(&response_text).map_err(|e| e.to_string())?;
            Ok(token_response)
        } else {
            let error_text = response.text().map_err(|e| e.to_string())?;
            Err(error_text)
        }
    }

    fn get_player_info(&self, access_token: &str) -> String {
        let response = self
            .client
            .get("https://littleskin.cn/api/players")
            .header("Authorization", format!("Bearer {}", access_token))
            .send();

        match response {
            Ok(resp) => match resp.text() {
                Ok(text) => text,
                Err(e) => format!("无法读取玩家信息响应: {}", e),
            },
            Err(e) => format!("无法发送玩家信息请求: {}", e),
        }
    }
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

/// 原有的 OAuth 登录命令（保留以兼容旧接口）
#[tauri::command]
pub async fn useMethod() -> Result<super::AccountInfo, String> {
    // 需要在派发阻塞任务之前重置，防止用户在 check_network_connection() 期间取消登录 (PR #105 CodeRabbit #3)
    LOGIN_CANCELLED.store(false, Ordering::SeqCst);
    tauri::async_runtime::spawn_blocking(|| {
        let mut client = LittleSkinClient::new();
        client.authenticate_and_return()
    })
    .await
    .map_err(|e| format!("LittleSkin OAuth 登录任务异常结束: {}", e))?
}

/// 取消正在等待中的 LittleSkin OAuth 登录。
#[tauri::command]
pub fn littleskin_cancel_login() {
    request_cancel();
}

/// 新命令：使用 LittleSkin 账号密码直接登录（返回玩家角色列表）
#[tauri::command]
pub fn use_method_with_credentials(
    username: String,
    password: String,
) -> Result<Vec<LittleSkinAccountResult>, String> {
    if username.trim().is_empty() {
        return Err("用户名不能为空".to_string());
    }
    if password.trim().is_empty() {
        return Err("密码不能为空".to_string());
    }
    authenticate_with_credentials(username.trim(), password.trim())
}
