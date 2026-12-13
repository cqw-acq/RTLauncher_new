//! LittleSkin 登录用到的辅助函数：网络探测、UUID 生成与格式化。

use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub(super) fn check_network_connection() -> Result<(), String> {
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

/// 生成 v4 UUID
pub(super) fn uuid_v4() -> String {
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
pub(super) fn format_uuid(id: &str) -> String {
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
