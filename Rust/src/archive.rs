//! Sparse, rebuildable JSONL indexes. The capture is always the source of truth.
use crate::capture::{self, Packet};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    hash::{DefaultHasher, Hasher},
    io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub const PAGE: usize = 128;
const MAX_LINE: u64 = 128 * 1024;
const MAX_INDEX: u64 = 96 * 1024 * 1024;
const MAGIC: &[u8] = b"TraceDeskIndex2\n";
const BLOCK_LIMIT: usize = 1_000_000;

#[derive(Default, Clone)]
pub struct Progress {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
}
impl Progress {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release)
    }
    pub fn fraction(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.
    }
    fn update(&self, done: u64, total: u64) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Acquire), "操作已取消");
        self.progress.store(
            (done as u128 * 1000 / total.max(1) as u128).min(1000) as usize,
            Ordering::Relaxed,
        );
        Ok(())
    }
}

pub fn read_line(f: &mut impl BufRead, buf: &mut Vec<u8>) -> Result<usize> {
    buf.clear();
    let n = Read::by_ref(f).take(MAX_LINE + 1).read_until(b'\n', buf)?;
    ensure!(n as u64 <= MAX_LINE, "单条记录超出 128 KiB");
    Ok(n)
}

#[derive(Serialize, Deserialize, Default, PartialEq, Eq, Debug)]
struct Stamp {
    bytes: u64,
    modified: u64,
    sample: u64,
}
fn stamp(f: &mut File) -> Result<Stamp> {
    let meta = f.metadata()?;
    let bytes = meta.len();
    let mut hash = DefaultHasher::new();
    let mut buf = [0u8; 4096];
    let n = bytes.min(buf.len() as u64) as usize;
    for offset in [0, bytes / 2 - (n as u64) / 2, bytes - n as u64] {
        f.seek(SeekFrom::Start(offset))?;
        f.read_exact(&mut buf[..n])?;
        hash.write(&buf[..n]);
    }
    f.rewind()?;
    Ok(Stamp {
        bytes,
        modified: meta.last_write_time(),
        sample: hash.finish(),
    })
}
#[derive(Serialize, Deserialize, Debug)]
struct Block {
    offset: u64,
    low: i64,
    high: i64,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Index {
    stamp: Stamp,
    rows: usize,
    blocks: Vec<Block>,
}
pub fn sidecar(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_os_string();
    p.push(".tdx");
    p.into()
}
impl Index {
    pub fn note(&mut self, offset: u64, p: &Packet) -> Result<()> {
        let t = p.time.timestamp_micros();
        if self.rows.is_multiple_of(PAGE) {
            ensure!(
                self.blocks.len() < BLOCK_LIMIT,
                "单卷超过 1.28 亿条，请减小录制分卷上限"
            );
            self.blocks.push(Block {
                offset,
                low: t,
                high: t,
            });
        } else if let Some(b) = self.blocks.last_mut() {
            b.low = b.low.min(t);
            b.high = b.high.max(t);
        }
        self.rows += 1;
        Ok(())
    }
    fn cached(path: &Path, stamp: &Stamp) -> Result<Option<Self>> {
        let name = sidecar(path);
        if !name.is_file() {
            return Ok(None);
        }
        let mut f = File::open(name)?;
        ensure!(f.metadata()?.len() <= MAX_INDEX, "索引文件过大");
        let mut buf = [0; 16];
        f.read_exact(&mut buf)?;
        ensure!(buf == MAGIC, "未知索引格式");
        let mut data = vec![];
        f.take(MAX_INDEX).read_to_end(&mut data)?;
        let i: Self = serde_json::from_slice(&data)?;
        ensure!(
            &i.stamp == stamp
                && i.rows <= PAGE * BLOCK_LIMIT
                && i.blocks.len() == i.rows.div_ceil(PAGE),
            "索引已过期"
        );
        ensure!(
            i.blocks.first().is_some_and(|b| b.offset == 0)
                && i.blocks
                    .iter()
                    .all(|b| b.offset < stamp.bytes && b.low <= b.high)
                && i.blocks.windows(2).all(|b| b[0].offset < b[1].offset),
            "索引偏移无效"
        );
        Ok(Some(i))
    }
    pub fn persist(mut self, path: &Path) -> Result<()> {
        self.stamp = stamp(&mut File::open(path)?)?;
        self.store(path)
    }
    fn store(&self, path: &Path) -> Result<()> {
        if self.rows == 0 {
            return Ok(());
        }
        let dest = sidecar(path);
        let mut temp = AtomicOutput::new(&dest)?;
        temp.writer.write_all(MAGIC)?;
        serde_json::to_writer(&mut temp.writer, self)?;
        if dest.exists() {
            let mut buf = [0; 16];
            File::open(&dest)?.read_exact(&mut buf)?;
            ensure!(buf == MAGIC, "同名索引非 TraceDesk 文件");
            temp.replace = true;
        }
        temp.finish()
    }
}
// Exports and repairs are never allowed to replace the chosen input or an
// existing file. Only our own recognised, derived indexes can be replaced.
pub struct AtomicOutput {
    pub writer: BufWriter<File>,
    tmp: PathBuf,
    dest: PathBuf,
    replace: bool,
}
impl AtomicOutput {
    pub fn new(path: &Path) -> Result<Self> {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = PathBuf::from(tmp);
        let f = File::create_new(&tmp)?;
        Ok(Self {
            writer: BufWriter::with_capacity(256 * 1024, f),
            tmp,
            dest: path.to_owned(),
            replace: false,
        })
    }
    pub fn finish(mut self) -> Result<()> {
        self.writer.flush()?;
        self.writer.get_ref().sync_data()?;
        if self.replace {
            fs::rename(&self.tmp, &self.dest)?
        } else {
            move_new(&self.tmp, &self.dest)?
        }
        self.tmp.clear();
        Ok(())
    }
}
impl Drop for AtomicOutput {
    fn drop(&mut self) {
        if !self.tmp.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.tmp);
        }
    }
}
pub fn move_new(from: &Path, to: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |s: &Path| s.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (a, b) = (wide(from), wide(to));
    // MoveFileW has no replace-existing flag. Both names are in the same directory.
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(a.as_ptr(), b.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("无法完成写入 {}", to.display()));
    }
    Ok(())
}

struct Volume {
    path: PathBuf,
    first: usize,
    index: Index,
}
impl Volume {
    fn reader(&self) -> Result<BufReader<File>> {
        let f = File::open(&self.path)?;
        let meta = f.metadata()?;
        ensure!(
            meta.len() == self.index.stamp.bytes
                && meta.last_write_time() == self.index.stamp.modified,
            "录制文件已改变，请重新打开"
        );
        Ok(BufReader::with_capacity(256 * 1024, f))
    }
}

#[derive(Default)]
pub struct Archive {
    volumes: Vec<Volume>,
    pub rows: usize,
    pub bytes: u64,
    pub cached: usize,
    pub unsaved: usize,
}
impl Archive {
    pub fn open(mut paths: Vec<PathBuf>, progress: &Progress) -> Result<Self> {
        ensure!(
            !paths.is_empty() && paths.len() <= 10000,
            "请选择 1–10000 个分卷"
        );
        paths.sort_by(|a, b| (a.parent(), a.file_stem()).cmp(&(b.parent(), b.file_stem())));
        paths.dedup();
        let mut total = 0u64;
        for p in &paths {
            ensure!(
                p.extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("jsonl")),
                "未完成的文件请先使用恢复功能"
            );
            total = total
                .checked_add(fs::metadata(p)?.len())
                .context("文件过大")?;
        }
        let mut result = Self::default();
        for path in paths {
            progress.update(result.bytes, total)?;
            let mut f = File::open(&path)?;
            let stamp0 = stamp(&mut f)?;
            if stamp0.bytes == 0 {
                continue;
            }
            let index = if let Ok(Some(index)) = Index::cached(&path, &stamp0) {
                result.cached += 1;
                index
            } else {
                let mut r = BufReader::with_capacity(512 * 1024, f);
                let mut idx = Index::default();
                let mut offset = 0u64;
                let mut line = vec![];
                while offset < stamp0.bytes {
                    if idx.rows % PAGE == 0 {
                        progress.update(result.bytes + offset, total)?;
                    }
                    let n = read_line(&mut r, &mut line)?;
                    ensure!(n > 0, "索引期间文件发生变化");
                    let p = capture::decode_record(&line).with_context(|| {
                        format!("{} 第 {} 行损坏，可另存恢复", path.display(), idx.rows + 1)
                    })?;
                    idx.note(offset, &p)?;
                    offset += n as u64;
                }
                ensure!(
                    stamp(&mut r.into_inner())? == stamp0,
                    "索引期间文件发生变化"
                );
                idx.stamp = stamp0;
                if idx.store(&path).is_err() {
                    result.unsaved += 1;
                }
                idx
            };
            let first = result.rows;
            result.rows += index.rows;
            result.bytes += index.stamp.bytes;
            result.volumes.push(Volume { path, first, index });
        }
        ensure!(result.rows > 0, "文件没有有效记录");
        progress.update(total, total)?;
        Ok(result)
    }
    pub fn parts(&self) -> usize {
        self.volumes.len()
    }
    pub fn name(&self) -> String {
        self.volumes
            .first()
            .and_then(|v| v.path.file_name())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    fn visit(
        &self,
        first: usize,
        end: usize,
        progress: &Progress,
        mut on: impl FnMut(usize, Packet) -> Result<bool>,
    ) -> Result<()> {
        ensure!(first < end && end <= self.rows, "记录范围无效");
        let from = self
            .volumes
            .partition_point(|v| v.first <= first)
            .saturating_sub(1);
        let mut buf = Vec::new();
        for v in &self.volumes[from..] {
            if v.first >= end {
                break;
            }
            let mut r = v.reader()?;
            let page = first.saturating_sub(v.first) / PAGE;
            r.seek(SeekFrom::Start(v.index.blocks[page].offset))?;
            let mut n = v.first + page * PAGE;
            while n < end.min(v.first + v.index.rows) {
                if n.is_multiple_of(PAGE) {
                    progress.update(n.saturating_sub(first) as u64, (end - first) as u64)?;
                }
                ensure!(read_line(&mut r, &mut buf)? > 0, "文件意外结束");
                if n >= first && !on(n, capture::decode_record(&buf)?)? {
                    return Ok(());
                }
                n += 1;
            }
        }
        progress.update(1, 1)?;
        Ok(())
    }
    pub fn range(&self, first: usize, count: usize, progress: &Progress) -> Result<Vec<Packet>> {
        ensure!((1..=capture::MAX).contains(&count), "每次最多载入 10000 条");
        let mut out = vec![];
        let mut bytes = 0;
        self.visit(
            first,
            first.saturating_add(count).min(self.rows),
            progress,
            |_, packet| {
                bytes += packet.data.len();
                if bytes > capture::INLINE_BYTES {
                    return Ok(false);
                }
                out.push(packet);
                Ok(true)
            },
        )?;
        Ok(out)
    }
    pub fn find(
        &self,
        first: usize,
        dir: usize,
        query: &str,
        progress: &Progress,
    ) -> Result<usize> {
        let pattern = query.trim().to_ascii_uppercase();
        let mut found = None;
        self.visit(first, self.rows, progress, |i, p| {
            if p.matches(dir, &pattern) {
                found = Some(i);
                Ok(false)
            } else {
                Ok(true)
            }
        })?;
        found.context("已到末尾，没有匹配的报文")
    }
    pub fn seek_time(&self, at: i64, progress: &Progress) -> Result<usize> {
        for v in &self.volumes {
            for (k, b) in v.index.blocks.iter().enumerate() {
                if k % 128 == 0 {
                    progress.update((v.first + k * PAGE) as u64, self.rows as u64)?;
                }
                if b.high < at {
                    continue;
                }
                let first = v.first + k * PAGE;
                let mut found = None;
                self.visit(
                    first,
                    (first + PAGE).min(v.first + v.index.rows),
                    progress,
                    |i, p| {
                        if p.time.timestamp_micros() >= at {
                            found = Some(i);
                            Ok(false)
                        } else {
                            Ok(true)
                        }
                    },
                )?;
                if let Some(i) = found {
                    return Ok(i);
                }
            }
        }
        bail!("时间晚于记录末尾")
    }
    pub fn export(
        &self,
        dest: &Path,
        format: usize,
        span: std::ops::Range<usize>,
        dir: usize,
        q: &str,
        progress: &Progress,
    ) -> Result<usize> {
        ensure!(!dest.exists(), "请选择新文件，避免覆盖历史数据");
        let mut tmp = AtomicOutput::new(dest)?;
        capture::export_header(&mut tmp.writer, format)?;
        let pattern = q.trim().to_ascii_uppercase();
        let mut count = 0;
        self.visit(span.start, span.end, progress, |_, p| {
            if p.matches(dir, &pattern) {
                capture::export_record(&mut tmp.writer, format, &p)?;
                count += 1;
            }
            Ok(true)
        })?;
        ensure!(count != 0, "没有符合导出条件的报文");
        tmp.finish()?;
        Ok(count)
    }
}

pub fn recover(source: &Path, dest: &Path, progress: &Progress) -> Result<(usize, usize)> {
    ensure!(!dest.exists(), "请选择新的恢复文件名");
    let mut f = File::open(source)?;
    let before = stamp(&mut f)?;
    let mut r = BufReader::with_capacity(256 * 1024, f);
    let mut tmp = AtomicOutput::new(dest)?;
    let mut line = vec![];
    let (mut kept, mut bad, mut offset) = (0, 0, 0u64);
    while offset < before.bytes {
        progress.update(offset, before.bytes)?;
        line.clear();
        let n = Read::by_ref(&mut r)
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        ensure!(n > 0, "恢复期间文件发生变化");
        offset += n as u64;
        if n as u64 > MAX_LINE {
            bad += 1;
            if !line.ends_with(b"\n") {
                loop {
                    progress.update(offset, before.bytes)?;
                    line.clear();
                    let n = Read::by_ref(&mut r)
                        .take(MAX_LINE)
                        .read_until(b'\n', &mut line)?;
                    offset += n as u64;
                    if n == 0 || line.ends_with(b"\n") {
                        break;
                    }
                }
            }
            continue;
        }
        match capture::decode_record(&line) {
            Ok(p) => {
                capture::write_json(&mut tmp.writer, &p)?;
                kept += 1;
            }
            Err(_) => bad += 1,
        }
    }
    ensure!(kept > 0, "没有可恢复的记录");
    ensure!(
        before == stamp(&mut r.into_inner())?,
        "文件仍在写入，请停止录制后恢复"
    );
    progress.update(1, 1)?;
    tmp.finish()?;
    Ok((kept, bad))
}

#[cfg(test)]
mod tests;
