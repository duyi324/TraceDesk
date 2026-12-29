//! Background recording, independent of painting and per-view display filters.
use crate::{
    archive::{Index, move_new},
    capture::{self, Packet},
};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const MIB: u64 = 1024 * 1024;
const QUEUE_BYTES: usize = 16 * 1024 * 1024;
const QUEUE_PACKETS: usize = 8192;
const EXT: [&str; 3] = ["jsonl", "txt", "bin"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub part_mib: u64,
    pub part_minutes: u64,
    pub part_rows: u64,
    pub budget_mib: u64,
    pub reserve_mib: u64,
    pub flush_ms: u64,
    pub durable: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            part_mib: 64,
            part_minutes: 60,
            part_rows: 250000,
            budget_mib: 0,
            reserve_mib: 256,
            flush_ms: 500,
            durable: false,
        }
    }
}
impl Policy {
    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=16384).contains(&self.part_mib)
                && self.part_minutes <= 10080
                && self.part_rows <= 100_000_000
                && self.budget_mib <= 16_777_216
                && self.reserve_mib <= 16_777_216
                && (100..=60000).contains(&self.flush_ms),
            "录制分卷或磁盘设置无效"
        );
        Ok(())
    }
}
#[derive(Default)]
pub struct Stats {
    pub saved: AtomicU64,
    pub bytes: AtomicU64,
    pub part: AtomicU64,
    pub missed: AtomicU64,
    pub index_errors: AtomicU64,
    pending: AtomicUsize,
}
impl Stats {
    pub fn snapshot(&self) -> [u64; 5] {
        [
            &self.saved,
            &self.bytes,
            &self.part,
            &self.missed,
            &self.index_errors,
        ]
        .map(|x| x.load(Ordering::Relaxed))
    }
}
#[derive(Clone)]
pub struct Input {
    sender: mpsc::SyncSender<Option<Packet>>,
    stats: Arc<Stats>,
}
impl Input {
    pub fn send(&self, p: &Packet) -> bool {
        let n = p.data.len() + p.source.len();
        let before = self.stats.pending.fetch_add(n, Ordering::Relaxed);
        if self.stats.missed.load(Ordering::Acquire) == 0
            && before + n <= QUEUE_BYTES
            && self.sender.try_send(Some(p.clone())).is_ok()
        {
            return true;
        }
        self.stats.pending.fetch_sub(n, Ordering::Relaxed);
        self.stats.missed.fetch_add(1, Ordering::Relaxed);
        false
    }
}
pub struct Recorder {
    input: Option<Input>,
    join: Option<std::thread::JoinHandle<Result<()>>>,
    pub stats: Arc<Stats>,
}
impl Recorder {
    pub fn start(path: &Path, id: u64, enabled: [bool; 3], policy: Policy) -> Result<Self> {
        let stats = Arc::new(Stats::default());
        let mut writer = Writer::new(path, id, enabled, policy, stats.clone())?;
        let (tx, rx) = mpsc::sync_channel::<Option<Packet>>(QUEUE_PACKETS);
        let input = Input {
            sender: tx,
            stats: stats.clone(),
        };
        let join = std::thread::Builder::new()
            .name("TraceDesk writer".into())
            .spawn(move || {
                loop {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(Some(p)) => {
                            writer
                                .stats
                                .pending
                                .fetch_sub(p.data.len() + p.source.len(), Ordering::Relaxed);
                            if let Err(e) = writer.push(&p) {
                                writer.stats.missed.fetch_add(1, Ordering::Relaxed);
                                // A quota is a clean stop. An I/O error leaves the current .part for repair.
                                if let Some(part) = writer.current.as_ref()
                                    && !part.fault
                                {
                                    writer.finish_part()?;
                                }
                                while let Ok(Some(_)) = rx.try_recv() {
                                    writer.stats.missed.fetch_add(1, Ordering::Relaxed);
                                }
                                return Err(e);
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => (),
                        Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    writer.check_flush()?;
                }
                writer.finish_part()?;
                ensure!(
                    writer.stats.missed.load(Ordering::Relaxed) == 0,
                    "录制队列已满，录制已停止。请检查磁盘速度"
                );
                Ok(())
            })?;
        Ok(Self {
            input: Some(input),
            join: Some(join),
            stats,
        })
    }
    pub fn input(&self) -> Input {
        self.input.as_ref().unwrap().clone()
    }
    pub fn done(&self) -> bool {
        self.stats.missed.load(Ordering::Relaxed) > 0
            || self.join.as_ref().is_some_and(|t| t.is_finished())
    }
    pub fn finish(&mut self) -> Result<()> {
        if let Some(i) = self.input.take() {
            let _ = i.sender.send(None);
        }
        if let Some(t) = self.join.take() {
            t.join().map_err(|_| anyhow!("录制线程异常退出"))??;
        }
        Ok(())
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

struct Stream {
    tmp: PathBuf,
    dest: PathBuf,
    data: BufWriter<File>,
    used: u64,
    format: usize,
}
struct Part {
    files: Vec<Stream>,
    index: Index,
    opened: Instant,
    bytes: u64,
    count: u64,
    fault: bool,
}
impl Part {
    fn flush(&mut self, durable: bool) -> Result<()> {
        for f in &mut self.files {
            f.data.flush()?;
            if durable {
                f.data.get_ref().sync_data()?;
            }
        }
        Ok(())
    }
}

fn available(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // This returns the space available to the caller, including volume quotas.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("查询磁盘可用空间失败");
    }
    Ok(bytes)
}

struct Writer {
    policy: Policy,
    stats: Arc<Stats>,
    folder: PathBuf,
    prefix: String,
    enabled: [bool; 3],
    current: Option<Part>,
    buffers: [Vec<u8>; 3],
    last_flush: Instant,
    free_checked: u64,
    free_bytes: u64,
    last_check: Instant,
}
impl Writer {
    fn new(
        folder: &Path,
        id: u64,
        enabled: [bool; 3],
        policy: Policy,
        stats: Arc<Stats>,
    ) -> Result<Self> {
        policy.validate()?;
        ensure!(enabled.iter().any(|e| *e), "未选择录制格式");
        ensure!(folder.is_dir(), "请选择有效目录");
        let prefix = format!(
            "TraceDesk-{}-{}-{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%f"),
            std::process::id(),
            id
        );
        let mut s = Self {
            policy,
            stats,
            folder: folder.into(),
            prefix,
            enabled,
            current: None,
            buffers: Default::default(),
            last_flush: Instant::now(),
            free_checked: 0,
            free_bytes: 0,
            last_check: Instant::now(),
        };
        s.space(0)?;
        s.start_part()?;
        Ok(s)
    }
    fn space(&mut self, added: u64) -> Result<()> {
        let used = self.stats.bytes.load(Ordering::Relaxed);
        ensure!(
            self.policy.budget_mib == 0 || used + added <= self.policy.budget_mib * MIB,
            "本次录制已达到 {} MiB 上限，已保留完成的记录",
            self.policy.budget_mib
        );
        if self.policy.reserve_mib == 0 {
            return Ok(());
        }
        if self.free_bytes == 0
            || self.last_check.elapsed() >= Duration::from_secs(1)
            || used - self.free_checked >= MIB
        {
            self.free_bytes = available(&self.folder)?;
            self.free_checked = used;
            self.last_check = Instant::now();
        }
        ensure!(
            self.free_bytes > self.policy.reserve_mib * MIB + (used - self.free_checked) + added,
            "剩余磁盘空间不足，已按预留 {} MiB 停止",
            self.policy.reserve_mib
        );
        Ok(())
    }
    fn start_part(&mut self) -> Result<()> {
        let part = self.stats.part.load(Ordering::Relaxed) + 1;
        let mut files = vec![];
        for (format, ext) in EXT.iter().enumerate() {
            if !self.enabled[format] {
                continue;
            }
            let name = format!("{}-{part:06}.{ext}", self.prefix);
            let dest = self.folder.join(&name);
            ensure!(!dest.exists(), "录制目标已存在");
            let tmp = self.folder.join(format!("{name}.part"));
            let file =
                File::create_new(&tmp).with_context(|| format!("无法创建 {}", tmp.display()))?;
            files.push(Stream {
                tmp,
                dest,
                data: BufWriter::with_capacity(256 * 1024, file),
                used: 0,
                format,
            });
        }
        self.current = Some(Part {
            files,
            index: Index::default(),
            opened: Instant::now(),
            bytes: 0,
            count: 0,
            fault: false,
        });
        self.stats.part.store(part, Ordering::Relaxed);
        Ok(())
    }
    fn finish_part(&mut self) -> Result<()> {
        if let Some(mut part) = self.current.take() {
            part.flush(true)?;
            for f in part.files {
                drop(f.data);
                if part.count == 0 {
                    std::fs::remove_file(&f.tmp)?;
                    continue;
                }
                move_new(&f.tmp, &f.dest)?;
                if f.format == 0 && std::mem::take(&mut part.index).persist(&f.dest).is_err() {
                    self.stats.index_errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        Ok(())
    }
    fn check_flush(&mut self) -> Result<()> {
        if self.last_flush.elapsed() >= Duration::from_millis(self.policy.flush_ms) {
            if let Some(part) = &mut self.current {
                part.flush(self.policy.durable)?
            }
            self.last_flush = Instant::now();
        }
        Ok(())
    }
    fn push(&mut self, p: &Packet) -> Result<()> {
        let mut delta = 0;
        for (i, buf) in self.buffers.iter_mut().enumerate() {
            if !self.enabled[i] {
                continue;
            }
            buf.clear();
            match i {
                0 => capture::write_json(buf, p)?,
                1 => writeln!(
                    buf,
                    "{}  {}  {}  {}",
                    p.time.to_rfc3339(),
                    if p.rx { "RX" } else { "TX" },
                    capture::hex(&p.data),
                    capture::ascii(&p.data)
                )?,
                _ => buf.extend(&p.data),
            }
            delta += buf.len() as u64;
        }
        self.space(delta)?;
        if let Some(part) = &self.current
            && part.count > 0
            && (part.bytes + delta > self.policy.part_mib * MIB
                || self.policy.part_rows != 0 && part.count >= self.policy.part_rows
                || self.policy.part_minutes != 0
                    && part.opened.elapsed().as_secs() >= self.policy.part_minutes * 60)
        {
            self.finish_part()?;
            self.start_part()?;
        }
        let part = self.current.as_mut().context("录制分卷已关闭")?;
        part.fault = true;
        for f in &mut part.files {
            let buf = &self.buffers[f.format];
            if f.format == 0 {
                part.index.note(f.used, p)?
            }
            f.data.write_all(buf)?;
            f.used += buf.len() as u64;
        }
        part.fault = false;
        part.count += 1;
        part.bytes += delta;
        self.stats.saved.fetch_add(1, Ordering::Relaxed);
        self.stats.bytes.fetch_add(delta, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
