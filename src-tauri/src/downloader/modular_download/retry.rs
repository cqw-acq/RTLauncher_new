use super::*;

pub(super) fn workers_for_size(_size: u64) -> usize {
    // 每个文件内部只开 1 个 worker，串行下载
    // 并发由外层 smart_batch_download 管理（文件级并发）
    1
}

pub(super) fn chunk_size_for(size: u64) -> u64 {
    if size < 2 * 1024 * 1024 {
        SMALL_CHUNK
    } else if size < 20 * 1024 * 1024 {
        MEDIUM_CHUNK
    } else {
        LARGE_CHUNK
    }
}

/// 带上限的指数退避：第 `failures` 次失败后应等待的时间。
/// failures = 0 表示还没失败过，不需要等待。
pub(super) fn retry_backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    let shift = (failures - 1).min(16);
    RETRY_BACKOFF_BASE
        .saturating_mul(1u32 << shift)
        .min(RETRY_BACKOFF_MAX)
}

/// 解析 `Retry-After` 响应头（仅支持秒数形式）
pub(super) fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

/// 分块请求收到了非成功的 HTTP 状态码（如 429 / 5xx）
#[derive(Debug)]
pub(super) struct ChunkHttpStatusError {
    pub(super) status: reqwest::StatusCode,
    pub(super) retry_after: Option<Duration>,
    pub(super) range: Range,
}

impl std::fmt::Display for ChunkHttpStatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "HTTP {} (bytes {}-{})",
            self.status, self.range.start, self.range.end
        )
    }
}

impl std::error::Error for ChunkHttpStatusError {}

/// 某个下载源已经在内部按上限重试过（例如分块重试次数用完），
/// 外层不应再对同一个 URL 整轮重试，只应切换到其他镜像或直接报错。
#[derive(Debug)]
pub(super) struct SourceRetriesExhausted(pub(super) String);

impl std::fmt::Display for SourceRetriesExhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceRetriesExhausted {}

/// 外层按下载源的重试计划：
/// - 在多个 URL（镜像）之间轮换，换到一个还没试过的源时不等待；
/// - 同一个 URL 最多尝试 `max_per_url` 次，再次尝试前按指数退避等待；
/// - 被标记为“已耗尽”的 URL 不再尝试；
/// - 所有 URL 累计最多尝试 `max_total` 次。
pub(super) struct UrlRetryPlan {
    pub(super) attempts: Vec<u32>,
    pub(super) exhausted: Vec<bool>,
    pub(super) cursor: usize,
    pub(super) total: u32,
    pub(super) max_per_url: u32,
    pub(super) max_total: u32,
}

impl UrlRetryPlan {
    pub(super) fn new(url_count: usize, max_per_url: u32, max_total: u32) -> Self {
        Self {
            attempts: vec![0; url_count],
            exhausted: vec![false; url_count],
            cursor: 0,
            total: 0,
            max_per_url,
            max_total,
        }
    }

    /// 返回下一次要尝试的 URL 下标，以及尝试前需要等待的退避时间；没有可尝试的源时返回 None。
    pub(super) fn next(&mut self) -> Option<(usize, Duration)> {
        let n = self.attempts.len();
        if n == 0 || self.total >= self.max_total {
            return None;
        }
        for step in 0..n {
            let i = (self.cursor + step) % n;
            if self.exhausted[i] || self.attempts[i] >= self.max_per_url {
                continue;
            }
            let delay = retry_backoff(self.attempts[i]);
            self.attempts[i] += 1;
            self.total += 1;
            self.cursor = (i + 1) % n;
            return Some((i, delay));
        }
        None
    }

    /// 该 URL 已在内部重试到上限，之后不再尝试
    pub(super) fn mark_exhausted(&mut self, index: usize) {
        if let Some(flag) = self.exhausted.get_mut(index) {
            *flag = true;
        }
    }
}

/// 可被取消的等待；返回 false 表示等待期间被取消
pub(super) async fn sleep_unless_cancelled(delay: Duration, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + delay;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        tokio::time::sleep((deadline - now).min(Duration::from_millis(100))).await;
    }
}
