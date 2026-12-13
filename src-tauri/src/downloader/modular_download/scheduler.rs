use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) struct Range {
    pub(super) start: u64,
    pub(super) end: u64,
}
impl Range {
    pub(super) fn size(&self) -> u64 {
        self.end.saturating_sub(self.start) + 1
    }
}

pub(super) struct ChunkTask {
    pub(super) range: Range,
    pub(super) started_at: Option<Instant>,
    pub(super) last_progress_at: Option<Instant>,
    pub(super) downloaded_in_chunk: Arc<AtomicU64>,
    /// 该分块已经失败过的次数；重试时沿用并递增，不会被清零
    pub(super) attempts: u32,
    pub(super) is_rescue: bool,
    /// 处于重试队列时，最早可以重新分配的时间（指数退避）
    pub(super) retry_at: Option<Instant>,
}

impl Clone for ChunkTask {
    fn clone(&self) -> Self {
        Self {
            range: self.range,
            started_at: self.started_at,
            last_progress_at: self.last_progress_at,
            downloaded_in_chunk: Arc::new(AtomicU64::new(
                self.downloaded_in_chunk.load(Ordering::Relaxed),
            )),
            attempts: self.attempts,
            is_rescue: self.is_rescue,
            retry_at: self.retry_at,
        }
    }
}

/// 分块失败后调度器给出的处理结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChunkRetryDecision {
    /// 已放入重试队列，`delay` 之后才会被重新分配
    Retry { attempts: u32, delay: Duration },
    /// 已达到 `MAX_ATTEMPTS_PER_CHUNK`，该下载源应当判定失败
    Exhausted { attempts: u32 },
}

pub(super) struct SharedDownloadState {
    pub(super) total_size: u64,
    pub(super) total_downloaded: Arc<AtomicU64>,
    pub(super) last_mile_enabled: AtomicBool,
    pub(super) failed: AtomicBool,
    /// 失败原因是分块重试次数用完（而不是取消 / 超时等）
    pub(super) retries_exhausted: AtomicBool,
    pub(super) error_msg: StdMutex<Option<String>>,
    pub(super) cancel: Arc<AtomicBool>,
}

pub(super) struct DynamicScheduler {
    pub(super) alloc_cursor: u64,
    pub(super) total_size: u64,
    pub(super) base_chunk: u64,
    pub(super) in_flight: VecDeque<ChunkTask>,
    /// 失败后等待重试的分块（保留 attempts，按 retry_at 退避）
    pub(super) retry_queue: VecDeque<ChunkTask>,
    pub(super) completed_offsets: VecDeque<(u64, u64)>,
    pub(super) total_downloaded: Arc<AtomicU64>,
    pub(super) last_mile_enabled: bool,
    pub(super) throughput_samples: VecDeque<(Instant, u64)>,
    pub(super) last_measured_bytes: u64,
    pub(super) current_throughput: u64,
}

impl DynamicScheduler {
    pub(super) fn new(total_size: u64, total_downloaded: Arc<AtomicU64>, base_chunk: u64) -> Self {
        Self {
            alloc_cursor: 0,
            total_size,
            base_chunk,
            in_flight: VecDeque::new(),
            retry_queue: VecDeque::new(),
            completed_offsets: VecDeque::new(),
            total_downloaded,
            last_mile_enabled: false,
            throughput_samples: VecDeque::new(),
            last_measured_bytes: 0,
            current_throughput: 0,
        }
    }

    pub(super) fn tick(&mut self) {
        let now = Instant::now();
        let current = self.total_downloaded.load(Ordering::Relaxed);
        let delta = current.saturating_sub(self.last_measured_bytes);
        self.throughput_samples.push_back((now, delta));
        self.last_measured_bytes = current;
        while let Some(&(t, _)) = self.throughput_samples.front() {
            if now.duration_since(t) > Duration::from_secs(8) {
                self.throughput_samples.pop_front();
            } else {
                break;
            }
        }
        if self.throughput_samples.len() >= 2 {
            let window_bytes: u64 = self.throughput_samples.iter().map(|(_, b)| *b).sum();
            let first_t = self
                .throughput_samples
                .front()
                .map(|(t, _)| *t)
                .unwrap_or(now);
            let last_t = self
                .throughput_samples
                .back()
                .map(|(t, _)| *t)
                .unwrap_or(now);
            let elapsed = last_t.duration_since(first_t).as_secs_f64().max(0.5);
            self.current_throughput = (window_bytes as f64 / elapsed) as u64;
        }
        let progress_ratio = if self.total_size > 0 {
            current as f64 / self.total_size as f64
        } else {
            0.0
        };
        if progress_ratio > LAST_MILE_THRESHOLD && !self.last_mile_enabled {
            self.last_mile_enabled = true;
        }
    }

    pub(super) fn alloc_next(&mut self) -> Option<ChunkTask> {
        // 失败的分块优先重试：沿用原来的 attempts（不清零），并且要等退避时间到了才重新分配
        if !self.retry_queue.is_empty() {
            let now = Instant::now();
            let ready = self
                .retry_queue
                .iter()
                .position(|c| c.retry_at.map_or(true, |t| t <= now));
            return match ready.and_then(|pos| self.retry_queue.remove(pos)) {
                Some(mut task) => {
                    task.started_at = Some(now);
                    task.last_progress_at = Some(now);
                    task.downloaded_in_chunk = Arc::new(AtomicU64::new(0));
                    task.retry_at = None;
                    self.in_flight.push_back(task.clone());
                    Some(task)
                }
                // 还有分块在退避中：暂停分配新分块，避免源站出错时换个分块继续高频请求
                None => None,
            };
        }
        if self.alloc_cursor < self.total_size {
            let remaining = self.total_size - self.alloc_cursor;
            let mut target_chunk = self.base_chunk;
            if self.last_mile_enabled {
                target_chunk = target_chunk.min(192 * 1024);
                if remaining < 5 * 1024 * 1024 {
                    target_chunk = target_chunk.min(128 * 1024);
                }
                if remaining < 1 * 1024 * 1024 {
                    target_chunk = target_chunk.min(64 * 1024);
                }
            }
            target_chunk = target_chunk.max(32 * 1024);
            let end = (self.alloc_cursor + target_chunk - 1).min(self.total_size - 1);
            let range = Range {
                start: self.alloc_cursor,
                end,
            };
            self.alloc_cursor = end + 1;
            let task = ChunkTask {
                range,
                started_at: Some(Instant::now()),
                last_progress_at: Some(Instant::now()),
                downloaded_in_chunk: Arc::new(AtomicU64::new(0)),
                attempts: 0,
                is_rescue: false,
                retry_at: None,
            };
            self.in_flight.push_back(task.clone());
            return Some(task);
        }
        self.try_rescue_stalled_chunk()
    }

    pub(super) fn try_rescue_stalled_chunk(&mut self) -> Option<ChunkTask> {
        let now = Instant::now();
        let mut best_idx: Option<usize> = None;
        let mut best_slow: Duration = Duration::from_secs(0);
        for (i, c) in self.in_flight.iter().enumerate() {
            let elapsed = c.started_at.map(|t| t.elapsed()).unwrap_or_default();
            let download = c.downloaded_in_chunk.load(Ordering::Relaxed);
            let remain = c.range.size().saturating_sub(download);
            if remain < 16 * 1024 {
                continue;
            }
            let remain_fraction = if download == 0 {
                if elapsed > STALL_DETECTION_INTERVAL {
                    elapsed
                } else {
                    continue;
                }
            } else {
                let avg_bps = (download as f64 / elapsed.as_secs_f64().max(0.1)) as u64;
                let threshold = if self.last_mile_enabled {
                    STALL_BYTES_PER_SEC * 3 / 2
                } else {
                    STALL_BYTES_PER_SEC
                };
                if elapsed > STALL_DETECTION_INTERVAL && avg_bps < threshold {
                    elapsed
                } else {
                    continue;
                }
            };
            if remain_fraction > best_slow {
                best_slow = remain_fraction;
                best_idx = Some(i);
            }
        }
        if let Some(idx) = best_idx {
            let c = &self.in_flight[idx];
            let orig_range = c.range;
            let orig_attempts = c.attempts;
            let current_downloaded = c.downloaded_in_chunk.load(Ordering::Relaxed);
            let new_start = orig_range
                .start
                .saturating_add(current_downloaded.max(orig_range.size() / 3));
            if new_start >= orig_range.end {
                return None;
            }
            let new_chunk = ChunkTask {
                range: Range {
                    start: new_start,
                    end: orig_range.end,
                },
                started_at: Some(Instant::now()),
                last_progress_at: Some(Instant::now()),
                downloaded_in_chunk: Arc::new(AtomicU64::new(0)),
                // 拆出来的救援分块继承原分块的失败次数，避免借拆分把重试计数清零
                attempts: orig_attempts,
                is_rescue: true,
                retry_at: None,
            };
            self.in_flight[idx].range = Range {
                start: orig_range.start,
                end: new_start.saturating_sub(1),
            };
            let out = new_chunk.clone();
            self.in_flight.push_back(new_chunk);
            let _ = now;
            return Some(out);
        }
        None
    }

    pub(super) fn mark_done(&mut self, start: u64, end: u64) {
        self.in_flight
            .retain(|c| !(c.range.start == start && c.range.end == end));
        if start == self.alloc_cursor {
            self.alloc_cursor = end + 1;
        }
        self.completed_offsets.push_back((start, end));
        if self.completed_offsets.len() > 64 {
            self.completed_offsets.pop_front();
        }
    }

    /// 记录一次分块失败。
    ///
    /// 失败次数沿用该分块已有的 attempts 再 +1（旧实现会回退 alloc_cursor，
    /// 导致同一范围被当作 attempts = 0 的新分块重新分配，重试上限永远触发不了）。
    /// 未达上限：放入重试队列，按指数退避（参考 Retry-After，但不超过上限）后再分配；
    /// 达到上限：返回 Exhausted，由调用方让整个下载源失败。
    pub(super) fn mark_chunk_failed(
        &mut self,
        chunk: &ChunkTask,
        retry_after: Option<Duration>,
    ) -> ChunkRetryDecision {
        let range = chunk.range;
        let tracked_attempts = self
            .in_flight
            .iter()
            .position(|c| c.range.start == range.start && c.range.end == range.end)
            .and_then(|pos| self.in_flight.remove(pos))
            .map(|c| c.attempts)
            .unwrap_or(0);
        let attempts = tracked_attempts.max(chunk.attempts).saturating_add(1);
        if attempts >= MAX_ATTEMPTS_PER_CHUNK {
            return ChunkRetryDecision::Exhausted { attempts };
        }
        let delay = retry_backoff(attempts)
            .max(retry_after.unwrap_or(Duration::ZERO))
            .min(RETRY_BACKOFF_MAX);
        self.retry_queue.push_back(ChunkTask {
            range,
            started_at: None,
            last_progress_at: None,
            downloaded_in_chunk: Arc::new(AtomicU64::new(0)),
            attempts,
            is_rescue: false,
            retry_at: Some(Instant::now() + delay),
        });
        ChunkRetryDecision::Retry { attempts, delay }
    }

    /// 距离最早一个待重试分块可以重新分配还要等多久；没有待重试分块时返回 None
    pub(super) fn next_retry_wait(&self) -> Option<Duration> {
        let now = Instant::now();
        self.retry_queue
            .iter()
            .map(|c| {
                c.retry_at
                    .map_or(Duration::ZERO, |t| t.saturating_duration_since(now))
            })
            .min()
    }

    pub(super) fn is_done(&self) -> bool {
        self.alloc_cursor >= self.total_size
            && self.in_flight.is_empty()
            && self.retry_queue.is_empty()
    }

    pub(super) fn remaining_ratio(&self) -> f64 {
        if self.total_size == 0 {
            return 0.0;
        }
        let done = self.total_downloaded.load(Ordering::Relaxed);
        1.0 - (done as f64 / self.total_size as f64)
    }

    pub(super) fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }
}
