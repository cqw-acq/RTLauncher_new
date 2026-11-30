//! LittleSkin 账户管理
//!
//! 提供两种登录方式：
//!   1. OAuth 方式（原有的，通过浏览器跳转授权）
//!   2. Yggdrasil 用户名/密码登录（PCL2 风格，无需浏览器）
//!
//! 数据库中每个 UUID 只存一条记录，支持多账户。

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlite::Connection;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::thread;
use std::time::{Duration, Instant};
use url::Url;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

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

// ---------------------------------------------------------------------------
// 数据库工具
// ---------------------------------------------------------------------------

/// 确保表存在（幂等，不 DROP）
fn ensure_tables(conn: &Connection) -> Result<(), String> {
    let queries = [
        "CREATE TABLE IF NOT EXISTS littleskin_user (
            uuid TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            access_token TEXT NOT NULL,
            refresh_token TEXT,
            tid_skin INTEGER,
            created_at INTEGER DEFAULT (strftime('%s','now'))
        );",
        "CREATE TABLE IF NOT EXISTS littleskin_token (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            access_token TEXT NOT NULL,
            refresh_token TEXT
        );",
    ];
    for q in queries {
        conn.execute(q).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 保存/更新 LittleSkin 玩家信息（以 uuid 为主键，实现多账户）
fn upsert_player(
    conn: &Connection,
    uuid: &str,
    name: &str,
    access_token: &str,
    refresh_token: Option<&str>,
    tid_skin: Option<i64>,
) -> Result<(), String> {
    let query = "INSERT INTO littleskin_user (uuid, name, access_token, refresh_token, tid_skin)
                 VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(uuid) DO UPDATE SET
                    name=excluded.name,
                    access_token=excluded.access_token,
                    refresh_token=excluded.refresh_token,
                    tid_skin=excluded.tid_skin;";
    let mut stmt = conn.prepare(query).map_err(|e| e.to_string())?;
    stmt.bind((1, uuid)).map_err(|e| e.to_string())?;
    stmt.bind((2, name)).map_err(|e| e.to_string())?;
    stmt.bind((3, access_token)).map_err(|e| e.to_string())?;
    stmt.bind((4, refresh_token.unwrap_or("")))
        .map_err(|e| e.to_string())?;
    stmt.bind((5, tid_skin.unwrap_or(0) as i64))
        .map_err(|e| e.to_string())?;
    stmt.next().map_err(|e| e.to_string())?;
    Ok(())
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

fn check_network_connection() -> Result<(), String> {
    let test_hosts = vec![
        ("8.8.8.8:53", "Google DNS"),
        ("1.1.1.1:53", "Cloudflare DNS"),
        ("114.114.114.114:53", "114 DNS"),
    ];

    for (host, _name) in test_hosts {
        if let Ok(mut addrs) = host.to_socket_addrs() {
            if let Some(addr) = addrs.next() {
                if TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok() {
                    return Ok(());
                }
            }
        }
    }

    Err("无法连接到网络，请检查网络连接后重试".to_string())
}

struct LittleSkinClient {
    client: Client,
    redirect_uri: String,
    client_id: String,
    client_secret: String,
}

/// 一次回调连接的处理结果
#[derive(Debug, PartialEq)]
enum CallbackOutcome {
    /// 收到了有效 code，已发送给主循环
    CodeSent,
    /// 用户拒绝授权，附带 error 描述
    Denied(String),
    /// 不是有效回调（无 code / state 不匹配 / 读取失败）
    Ignored,
    /// 读取超过该连接的截止时间，或收到停止信号
    TimedOut,
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &str,
) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        reason,
        body.len(),
        body
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

/// 处理一次浏览器回调连接。
///
/// - 每 200ms 检查一次 `stop`，以保证取消能及时生效；
/// - 每个连接有自己的 `header_deadline`，超时就丢弃该连接；
/// - state 校验通过后再处理 code / error。
fn handle_callback_connection(
    mut stream: TcpStream,
    expected_state: &str,
    code_tx: &mpsc::Sender<String>,
    stop: &AtomicBool,
    header_deadline: Duration,
) -> CallbackOutcome {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let deadline = Instant::now() + header_deadline;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];

    loop {
        if stop.load(Ordering::SeqCst) || Instant::now() >= deadline {
            return CallbackOutcome::TimedOut;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
                if buf.len() > 64 * 1024 {
                    break;
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(_) => return CallbackOutcome::Ignored,
        }
    }

    let request = String::from_utf8_lossy(&buf).to_string();
    let first_line = request.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("");

    let query_pairs: HashMap<String, String> = Url::parse(&format!("http://localhost{}", path))
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default();

    let state_ok = query_pairs
        .get("state")
        .map(|s| s == expected_state)
        .unwrap_or(false);

    if !state_ok {
        let body = "<html><body><h1>未收到授权码，请回到启动器重试</h1></body></html>";
        let _ = write_http_response(&mut stream, 400, "Bad Request", body);
        return CallbackOutcome::Ignored;
    }

    if let Some(err) = query_pairs.get("error") {
        let desc = query_pairs
            .get("error_description")
            .cloned()
            .unwrap_or_default();
        let body = "<html><body><h1>已拒绝授权，请回到启动器重试</h1></body></html>";
        let _ = write_http_response(&mut stream, 400, "Bad Request", body);
        return CallbackOutcome::Denied(format!("{}:{}", err, desc));
    }

    if let Some(code) = query_pairs.get("code") {
        let _ = code_tx.send(code.clone());
        let body = "<html><body><h1>已收到授权，请回到启动器查看结果</h1></body></html>";
        let _ = write_http_response(&mut stream, 200, "OK", body);
        return CallbackOutcome::CodeSent;
    }

    let body = "<html><body><h1>未收到授权码，请回到启动器重试</h1></body></html>";
    let _ = write_http_response(&mut stream, 400, "Bad Request", body);
    CallbackOutcome::Ignored
}

/// 回调监听循环：串行处理每个连接，收到 code 或用户拒绝授权时退出。
///
/// 单独抽出来是为了能用一个本地 `TcpListener` 直接测「空闲连接被丢弃后，
/// 真实回调仍然能被接住」(PR #105 cqw-acq nit 4)。
fn run_callback_listener(
    listener: TcpListener,
    expected_state: &str,
    code_tx: &mpsc::Sender<String>,
    stop: &AtomicBool,
    header_timeout: Duration,
) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                match handle_callback_connection(
                    stream,
                    expected_state,
                    code_tx,
                    stop,
                    header_timeout,
                ) {
                    CallbackOutcome::CodeSent => break,
                    CallbackOutcome::Denied(msg) => {
                        let _ = code_tx.send(format!("__error__:{}", msg));
                        break;
                    }
                    // 不是有效回调 / 这个连接超期：丢掉它，继续 accept 下一个
                    CallbackOutcome::Ignored | CallbackOutcome::TimedOut => continue,
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::Interrupted
                    || e.kind() == std::io::ErrorKind::ConnectionAborted =>
            {
                // 临时错误，不退出监听
                thread::sleep(Duration::from_millis(100));
            }
            Err(_) => break,
        }
    }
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
// Yggdrasil 用户名/密码登录方式（PCL2 风格，无需浏览器）
// ---------------------------------------------------------------------------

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
    let conn = Connection::open(super::db_path()).map_err(|e| e.to_string())?;
    ensure_tables(&conn)?;
    for r in &results {
        upsert_player(&conn, &r.uuid, &r.name, &r.access_token, None, None)?;
    }

    Ok(results)
}

// ---------------------------------------------------------------------------
// 辅助函数
// ---------------------------------------------------------------------------

/// 生成 v4 UUID
fn uuid_v4() -> String {
    // 简单的随机 UUID v4 生成（纯 Rust，无需额外 crate）
    let mut bytes = [0u8; 16];
    // 用时间 + 伪随机填充
    let now = Instant::now();
    let ns = now.elapsed().as_nanos() as u64;
    bytes[0..8].copy_from_slice(&ns.to_le_bytes());
    bytes[8..16].copy_from_slice(&(ns.wrapping_mul(0x9E3779B97F4A7C15)).to_le_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3F) | 0x80; // variant RFC4122

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11],
        bytes[12], bytes[13], bytes[14], bytes[15],
    )
}

/// 将无连字符的 UUID 格式化为标准 8-4-4-4-12 形式
fn format_uuid(id: &str) -> String {
    let clean: String = id.chars().filter(|c| c.is_alphanumeric()).collect();
    if clean.len() == 32 {
        format!(
            "{}-{}-{}-{}-{}",
            &clean[0..8],
            &clean[8..12],
            &clean[12..16],
            &clean[16..20],
            &clean[20..32],
        )
    } else {
        id.to_string()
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

#[cfg(test)]
mod callback_tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    fn run_one(
        request: &'static [u8],
        expected_state: &str,
        hold_ms: u64,
        cancelled: bool,
    ) -> (CallbackOutcome, Option<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let client = thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            if !request.is_empty() {
                let _ = stream.write_all(request);
            }
            // 保持连接，让服务端能读到 deadline（超时测试要传更长的 hold_ms）
            thread::sleep(Duration::from_millis(hold_ms));
        });

        let (stream, _) = listener.accept().unwrap();
        let (tx, rx) = mpsc::channel::<String>();
        let stop = AtomicBool::new(cancelled);

        let outcome = handle_callback_connection(
            stream,
            expected_state,
            &tx,
            &stop,
            Duration::from_millis(800),
        );

        client.join().unwrap();
        let received = rx.try_recv().ok();
        (outcome, received)
    }

    #[test]
    fn sends_code_when_state_matches() {
        let (outcome, received) = run_one(
            b"GET /?code=abc123&state=good HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "good",
            400,
            false,
        );
        assert_eq!(outcome, CallbackOutcome::CodeSent);
        assert_eq!(received.as_deref(), Some("abc123"));
    }

    #[test]
    fn ignores_callback_with_wrong_state() {
        let (outcome, received) = run_one(
            b"GET /?code=abc123&state=wrong HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "good",
            400,
            false,
        );
        assert_eq!(outcome, CallbackOutcome::Ignored);
        assert!(received.is_none());
    }

    #[test]
    fn ignores_request_without_code() {
        let (outcome, received) = run_one(
            b"GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "good",
            400,
            false,
        );
        assert_eq!(outcome, CallbackOutcome::Ignored);
        assert!(received.is_none());
    }

    #[test]
    fn reports_denied_authorization() {
        let (outcome, _) = run_one(
            b"GET /?error=access_denied&error_description=user&state=good HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "good",
            400,
            false,
        );
        assert_eq!(
            outcome,
            CallbackOutcome::Denied("access_denied:user".to_string())
        );
    }

    #[test]
    fn times_out_silent_connection() {
        // 连接后不发数据，并且保持 1.5 秒（> 800ms deadline）
        let (outcome, _) = run_one(b"", "good", 1500, false);
        assert_eq!(outcome, CallbackOutcome::TimedOut);
    }

    #[test]
    fn reports_cancelled_when_stop_already_set() {
        // 用户已经点了取消：连接一个字节都不读，直接返回 TimedOut，
        // 主循环那边会翻译成 [CANCELLED]
        let (outcome, received) = run_one(b"", "good", 400, true);
        assert_eq!(outcome, CallbackOutcome::TimedOut);
        assert!(received.is_none());
    }

    #[test]
    fn drops_silent_connection_and_accepts_real_callback() {
        // 回归 #100 的卡死场景：先来一个不发数据的空闲连接（浏览器预连接），
        // 真实回调排在第二个连接上，必须能把空闲连接丢掉再接住它
        // (PR #105 cqw-acq nit 1)
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let (tx, rx) = mpsc::channel::<String>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            run_callback_listener(
                listener,
                "good",
                &tx,
                &stop_clone,
                Duration::from_millis(300),
            );
        });

        // 第一个连接：连上就不发数据
        let silent = TcpStream::connect(addr).unwrap();
        thread::sleep(Duration::from_millis(100));

        // 第二个连接：真正的授权回调
        let mut real = TcpStream::connect(addr).unwrap();
        let _ =
            real.write_all(b"GET /?code=abc123&state=good HTTP/1.1\r\nHost: localhost\r\n\r\n");

        let code = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("空闲连接超期后，真实回调应该被接住");
        assert_eq!(code, "abc123");

        drop(silent);
        let _ = handle.join();
    }

    #[test]
    fn keeps_listening_after_wrong_state_callback() {
        // 本机网页伪造一个 state 不匹配的回调：监听不能退出，
        // 后面真正的回调仍然要被接住 (PR #105 CodeRabbit)
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let (tx, rx) = mpsc::channel::<String>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            run_callback_listener(listener, "good", &tx, &stop_clone, Duration::from_millis(800));
        });

        // 伪造回调：带 code 但 state 不对
        let mut fake = TcpStream::connect(addr).unwrap();
        let _ = fake.write_all(b"GET /?code=fake&state=wrong HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let _ = fake.set_read_timeout(Some(Duration::from_secs(2)));
        let mut scratch = [0u8; 256];
        let _ = fake.read(&mut scratch);
        drop(fake);

        // 真正的回调
        let mut real = TcpStream::connect(addr).unwrap();
        let _ = real.write_all(b"GET /?code=abc123&state=good HTTP/1.1\r\nHost: localhost\r\n\r\n");

        let code = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("伪造回调之后，真实回调仍应被接住");
        assert_eq!(code, "abc123");

        stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
    }

    #[test]
    fn denial_reaches_waiter_and_stops_listener() {
        // 浏览器里点「拒绝」：监听线程要把 __error__ 发给主循环，然后退出
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let (tx, rx) = mpsc::channel::<String>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            run_callback_listener(listener, "good", &tx, &stop_clone, Duration::from_millis(800));
        });

        let mut conn = TcpStream::connect(addr).unwrap();
        let _ = conn.write_all(
            b"GET /?error=access_denied&error_description=user&state=good HTTP/1.1\r\nHost: localhost\r\n\r\n",
        );

        let msg = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("拒绝授权应该立刻通知主循环，而不是等超时");
        assert!(msg.starts_with("__error__:access_denied"), "实际收到: {}", msg);

        let _ = handle.join();
    }

    #[test]
    fn releases_port_after_cancel() {
        // 取消后监听线程退出，端口必须能重新绑定 —— 对应「取消后立刻重试不报端口占用」
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let (tx, _rx) = mpsc::channel::<String>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            run_callback_listener(listener, "good", &tx, &stop_clone, Duration::from_secs(5));
        });

        thread::sleep(Duration::from_millis(60));
        stop.store(true, Ordering::SeqCst);
        let _ = handle.join();

        // 端口释放可能有极短延迟，重试几次
        let mut rebound = None;
        for _ in 0..40 {
            if let Ok(l) = TcpListener::bind(addr) {
                rebound = Some(l);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(rebound.is_some(), "监听线程退出后 {} 仍被占用", addr);
    }
}
