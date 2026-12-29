//! Asynchronous history browser. At most the current page, one page of
//! read-ahead and a bounded analysis selection are in memory.
mod ui;
use super::*;
use crate::archive::{self, Archive, PAGE, Progress};
use anyhow::{Context as _, Result, ensure};
use chrono::{DateTime, Local, NaiveTime, TimeZone};
use std::sync::Arc;

const SPEED: [f64; 7] = [0.1, 0.25, 0.5, 1., 2., 5., 10.];

enum Event {
    Opened(Arc<Archive>, Vec<Packet>),
    Page(usize, Vec<Packet>),
    Next(Vec<Packet>),
    Analyze(String, Vec<Packet>),
    Note(String),
}
struct Job {
    name: &'static str,
    progress: Progress,
    result: mpsc::Receiver<Result<Event>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.progress.cancel()
    }
}
impl Job {
    fn run(
        name: &'static str,
        task: impl FnOnce(&Progress) -> Result<Event> + Send + 'static,
    ) -> Self {
        let progress = Progress::default();
        let handle = progress.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let _ = tx.send(task(&handle));
        });
        Self {
            name,
            progress,
            result,
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    pub open: bool,
    doc: Option<Document>,
    job: Option<Job>,
    error: String,
    note: String,
}
struct Document {
    source: Arc<Archive>,
    page: Vec<Packet>,
    offset: usize,
    selected: usize,
    jump: usize,
    time: String,
    dir: usize,
    query: String,
    low: usize,
    high: usize,
    format: usize,
    speed: usize,
    clock: f64,
    last: Option<Instant>,
    ahead: Option<Vec<Packet>>,
    follow: bool,
}

fn at_time(s: &str, current: &Packet) -> Result<i64> {
    let s = s.trim();
    if let Ok(v) = DateTime::parse_from_rfc3339(s) {
        return Ok(v.timestamp_micros());
    }
    let time = NaiveTime::parse_from_str(s, "%H:%M:%S%.f")
        .context("时间格式示例 14:30:00.123 或带时区的 RFC3339 时间")?;
    Ok(Local
        .from_local_datetime(&current.time.date_naive().and_time(time))
        .single()
        .context("时区转换失败")?
        .timestamp_micros())
}
impl Document {
    fn new(source: Arc<Archive>, page: Vec<Packet>) -> Self {
        let high = source.rows.min(MAX);
        let time = page[0].time.format("%H:%M:%S%.6f").to_string();
        Self {
            source,
            page,
            offset: 0,
            selected: 0,
            jump: 1,
            time,
            dir: 0,
            query: String::new(),
            low: 1,
            high,
            format: 0,
            speed: 3,
            clock: 0.,
            last: None,
            ahead: None,
            follow: false,
        }
    }
    fn pause(&mut self) {
        self.last = None;
        self.clock = 0.;
    }
    fn select(&mut self, i: usize) {
        self.selected = i;
        self.jump = self.offset + i + 1;
        self.follow = true;
    }
    fn load(&mut self, first: usize, rows: Vec<Packet>) {
        self.pause();
        self.offset = first;
        self.page = rows;
        self.ahead = None;
        self.select(0);
        self.time = self.page[0].time.format("%H:%M:%S%.6f").to_string();
    }
    fn page_job(&mut self, first: usize, play: bool) -> Job {
        self.pause();
        let source = self.source.clone();
        if play {
            self.last = Some(Instant::now())
        }
        Job::run("读取分卷", move |control| {
            let rows = source.range(first, PAGE, control)?;
            Ok(Event::Page(first, rows))
        })
    }
    fn next(&self) -> usize {
        self.offset + self.selected + 1
    }
    fn end(&self) -> bool {
        self.next() >= self.source.rows
    }
    fn advance(&mut self, now: Instant) -> Option<Job> {
        let last = self.last.replace(now)?;
        self.clock += now.saturating_duration_since(last).as_secs_f64() * 1e6 * SPEED[self.speed];
        while !self.end() {
            let within = self.selected + 1 < self.page.len();
            let next = if within {
                &self.page[self.selected + 1]
            } else if let Some(v) = &self.ahead {
                &v[0]
            } else {
                break;
            };
            let gap = (next.time - self.page[self.selected].time)
                .num_microseconds()
                .unwrap_or(0)
                .max(0) as f64;
            if self.clock < gap {
                break;
            }
            self.clock -= gap;
            if within {
                self.select(self.selected + 1)
            } else {
                self.offset += self.page.len();
                self.page = self.ahead.take().unwrap();
                self.select(0)
            }
        }
        if self.end() {
            self.pause();
            return None;
        }
        let first = self.offset + self.page.len();
        if self.ahead.is_none() && first < self.source.rows {
            let src = self.source.clone();
            return Some(Job::run("预读下一页", move |ctrl| {
                Ok(Event::Next(src.range(first, PAGE, ctrl)?))
            }));
        }
        None
    }
    fn analyze(&mut self, lo: usize, hi: usize) -> Result<Job> {
        ensure!(lo > 0 && lo <= hi && hi <= self.source.rows, "分析范围无效");
        ensure!(hi - lo < MAX, "单次分析最多 10000 条，更大的范围可直接导出");
        let src = self.source.clone();
        self.pause();
        Ok(Job::run("载入分析选区", move |control| {
            let v = src.range(lo - 1, hi - lo + 1, control)?;
            ensure!(v.len() == hi - lo + 1, "选区载荷超过 32 MiB，请缩小范围");
            Ok(Event::Analyze(format!("{}  #{lo}–{hi}", src.name()), v))
        }))
    }
}
fn open(paths: Vec<PathBuf>, small: bool, progress: &Progress) -> Result<Event> {
    if small && paths.len() == 1 && paths[0].metadata()?.len() <= 768 * 1024 {
        let data = crate::capture::load(&paths[0]).context("无法打开记录，可在录制浏览器中恢复")?;
        ensure!(!data.is_empty(), "文件没有有效记录");
        return Ok(Event::Analyze(
            paths[0]
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            data,
        ));
    }
    let src = Arc::new(Archive::open(paths, progress)?);
    if small && src.rows <= MAX && src.bytes <= crate::capture::INLINE_BYTES as u64 {
        let data = src.range(0, src.rows, progress)?;
        return Ok(Event::Analyze(src.name(), data));
    }
    let data = src.range(0, PAGE, progress)?;
    Ok(Event::Opened(src, data))
}

impl History {
    pub(super) fn pause(&mut self) {
        if let Some(d) = &mut self.doc {
            d.pause()
        }
    }
    pub(super) fn choose(&mut self, small: bool) {
        if self.job.is_some() {
            self.open = true;
            return;
        }
        let Some(paths) = rfd::FileDialog::new()
            .add_filter("JSONL 分卷", &["jsonl"])
            .pick_files()
        else {
            return;
        };
        self.open = true;
        if let Some(d) = &mut self.doc {
            d.pause()
        }
        self.error.clear();
        self.note.clear();
        self.job = Some(Job::run("校验记录并建立索引", move |p| {
            open(paths, small, p)
        }));
    }
    fn repair(&mut self) {
        let Some(src) = rfd::FileDialog::new()
            .add_filter("JSONL / JSONL.part", &["part", "jsonl"])
            .pick_file()
        else {
            return;
        };
        let filename = src
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if !filename.to_ascii_lowercase().ends_with(".jsonl.part")
            && !filename.to_ascii_lowercase().ends_with(".jsonl")
        {
            self.error = "只能恢复 JSONL 录制文件".into();
            return;
        }
        let Some(dest) = rfd::FileDialog::new()
            .set_file_name(format!("{filename}.recovered.jsonl"))
            .add_filter("JSONL", &["jsonl"])
            .save_file()
        else {
            return;
        };
        self.error.clear();
        self.note.clear();
        if let Some(d) = &mut self.doc {
            d.pause()
        }
        self.job = Some(Job::run("校验并另存恢复", move |p| {
            let (ok, bad) = archive::recover(&src, &dest, p)?;
            Ok(Event::Note(format!(
                "已恢复 {ok} 条，跳过 {bad} 行    {}",
                dest.display()
            )))
        }));
    }
    pub(super) fn preview(&mut self) {
        self.open = true;
        if let Some(path) = std::env::args_os().skip_while(|s| s != "--history").nth(1)
            && let Ok(Event::Opened(src, rows)) =
                open(vec![path.into()], false, &Progress::default())
        {
            self.doc = Some(Document::new(src, rows));
        }
    }
    fn poll(&mut self, ctx: &Context) -> Option<(String, Vec<Packet>)> {
        if let Some(job) = &self.job {
            let event = match job.result.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(25));
                    return None;
                }
                Err(_) => Err(anyhow::anyhow!("读取线程意外退出")),
            };
            self.job = None;
            self.error.clear();
            match event {
                Ok(Event::Opened(src, page)) => {
                    self.note = if src.unsaved != 0 {
                        format!("{} 卷未能写入索引，本次仍可浏览", src.unsaved)
                    } else {
                        String::new()
                    };
                    self.doc = Some(Document::new(src, page))
                }
                Ok(Event::Page(first, page)) => {
                    if let Some(d) = &mut self.doc {
                        let play = d.last.is_some();
                        d.load(first, page);
                        if play {
                            d.last = Some(Instant::now())
                        }
                    }
                }
                Ok(Event::Next(rows)) => {
                    if let Some(d) = &mut self.doc {
                        d.ahead = Some(rows)
                    }
                }
                Ok(Event::Analyze(name, rows)) => {
                    self.open = false;
                    return Some((name, rows));
                }
                Ok(Event::Note(note)) => self.note = note,
                Err(e) => {
                    if let Some(d) = &mut self.doc {
                        d.pause()
                    }
                    self.error = format!("{e:#}");
                }
            }
        }
        if let Some(d) = &mut self.doc
            && self.open
            && d.last.is_some()
        {
            self.job = d.advance(Instant::now());
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        None
    }
}
impl Studio {
    pub(super) fn history_window(&mut self, ctx: &Context) {
        if let Some((name, data)) = self.history.poll(ctx) {
            self.next += 1;
            let mut pane = Pane::new(self.next, Draft::new(demo_source()));
            pane.d.modules = (0..views::VISUALS).collect();
            pane.load_record(name, data);
            self.panes.push(pane);
            self.layout.zoom = None;
        }
        if self.history.open {
            self.history.window(ctx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_preserves_gap_across_page_and_part() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.jsonl");
        let b = tmp.path().join("b.jsonl");
        let mut p = demo(0);
        let origin = p.time;
        let rows: Vec<_> = (0..260)
            .map(|i| {
                p.id = i + 1;
                p.time = origin
                    + chrono::Duration::milliseconds(
                        i as i64 * 10 + if i >= 128 { 100 } else { 0 },
                    );
                p.clone()
            })
            .collect();
        save(&a, 0, rows[..128].iter()).unwrap();
        save(&b, 0, rows[128..].iter()).unwrap();
        let Event::Opened(source, page) = open(vec![b, a], false, &Progress::default()).unwrap()
        else {
            panic!()
        };
        let mut d = Document::new(source, page);
        let start = Instant::now();
        d.last = Some(start);
        let job = d.advance(start).unwrap();
        let Event::Next(next) = job
            .result
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
        else {
            panic!()
        };
        d.ahead = Some(next);
        assert!(d.advance(start + Duration::from_millis(1379)).is_none());
        assert_eq!(d.next(), 128);
        let next = d.advance(start + Duration::from_millis(1380)).unwrap();
        assert_eq!(d.next(), 129);
        assert_eq!(d.page[d.selected].id, 129);
        let Event::Next(rows) = next
            .result
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
        else {
            panic!()
        };
        d.ahead = Some(rows);
        d.speed = 6;
        d.advance(start + Duration::from_millis(1600));
        assert!(d.end() && d.last.is_none());
        assert_eq!(d.next(), 260);
        assert!(d.analyze(200, 2).is_err());
        let read = d.analyze(121, 130).unwrap();
        let Event::Analyze(_, v) = read
            .result
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(v.len(), 10);
        assert_eq!(v[9].id, 130);
        assert_eq!(
            at_time(&p.time.to_rfc3339(), &p).unwrap(),
            p.time.timestamp_micros()
        );
    }
    #[test]
    fn small_file_uses_existing_replay() {
        let file = PathBuf::from("examples/Lab/Protocols.jsonl");
        let Event::Analyze(name, rows) = open(vec![file], true, &Progress::default()).unwrap()
        else {
            panic!()
        };
        assert_eq!(name, "Protocols.jsonl");
        assert_eq!(rows.len(), 5);
    }
}
