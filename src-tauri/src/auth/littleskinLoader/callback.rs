//! LittleSkin OAuth 浏览器回调监听：接收回调连接、校验 state，把授权码交给主循环。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use url::Url;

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
pub(super) fn run_callback_listener(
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

#[cfg(test)]
mod callback_tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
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
