//! A single driver reader per channel within this process. A slow view only
//! affects its own bounded queue. Direct serial sessions remain exclusive.
use super::*;
use crate::recording;
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicU64, AtomicUsize},
};
static SOURCES: Mutex<Vec<(usize, String, Weak<Hub>)>> = Mutex::new(Vec::new());

#[derive(Default)]
pub struct Counters {
    dropped: AtomicU64,
    unseen_gaps: AtomicU64,
}
struct Subscriber {
    id: usize,
    view: SyncSender<Result<Packet>>,
    stats: Arc<Counters>,
    direction: usize,
    query: String,
    recorder: Option<recording::Input>,
    sequence: u64,
    skipped: u32,
    traffic: Traffic,
}
impl Subscriber {
    fn publish(&mut self, mut p: Packet) {
        if !p.matches(self.direction, &self.query) {
            self.stats
                .unseen_gaps
                .fetch_add(p.lost as u64, Ordering::Relaxed);
            return;
        }
        self.sequence += 1;
        p.id = self.sequence;
        self.traffic.observe(&p);
        if self.recorder.as_ref().is_some_and(|w| !w.send(&p)) {
            // Stop sending to a failed writer but keep all other readers running.
            self.recorder = None;
        }
        p.skipped = self.skipped;
        self.skipped = 0;
        if let Err(mpsc::TrySendError::Full(Ok(packet))) = self.view.try_send(Ok(p)) {
            self.skipped = packet.skipped.saturating_add(1);
            self.stats.dropped.fetch_add(1, Ordering::Relaxed);
            self.stats
                .unseen_gaps
                .fetch_add(packet.lost as u64, Ordering::Relaxed);
        }
    }
}

pub(crate) struct Hub {
    readers: Mutex<Vec<Subscriber>>,
    pub(super) opened: Arc<AtomicBool>,
    stopped: AtomicBool,
    pub(super) commands: SyncSender<Vec<u8>>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
}
impl Hub {
    fn new() -> (Arc<Self>, Receiver<Vec<u8>>) {
        let (commands, rx) = mpsc::sync_channel(16);
        (
            Arc::new(Self {
                readers: Mutex::new(vec![]),
                opened: Arc::new(AtomicBool::new(false)),
                stopped: AtomicBool::new(false),
                commands,
                thread: Mutex::new(None),
            }),
            rx,
        )
    }
    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub(crate) fn ready(&self) {
        self.opened.store(true, Ordering::Release);
    }
    pub(crate) fn publish(&self, p: Packet) {
        let mut readers = self.readers.lock().unwrap();
        if let Some((last, others)) = readers.split_last_mut() {
            for sub in others {
                sub.publish(p.clone())
            }
            last.publish(p);
        }
    }
    fn finish(&self, result: Result<()>) {
        let mut readers = self.readers.lock().unwrap();
        self.stopped.store(true, Ordering::Release);
        if let Err(error) = result {
            let msg = format!("{error:#}");
            for sub in readers.iter() {
                let _ = sub.view.try_send(Err(anyhow::anyhow!("{msg}")));
            }
        }
        readers.clear();
    }
    fn subscribe(self: &Arc<Self>, s: Subscriber, input: Receiver<Result<Packet>>) -> Session {
        let id = s.id;
        let counters = s.stats.clone();
        let mut readers = self.readers.lock().unwrap();
        if self.stopped() {
            let _ = s
                .view
                .try_send(Err(anyhow::anyhow!("采集源已退出，请重新启动")));
        } else {
            readers.push(s)
        }
        drop(readers);
        Session {
            opened: self.opened.clone(),
            input,
            send: self.commands.clone(),
            owner: Some((self.clone(), id)),
            counters,
        }
    }
}

pub struct Session {
    pub opened: Arc<AtomicBool>,
    pub input: Receiver<Result<Packet>>,
    pub send: SyncSender<Vec<u8>>,
    owner: Option<(Arc<Hub>, usize)>,
    counters: Arc<Counters>,
}
impl Session {
    #[cfg(test)]
    pub fn start(c: Config) -> Self {
        Self::attach(c, 0, String::new(), None, Default::default())
    }
    #[cfg(test)]
    pub fn mock(tx: SyncSender<Vec<u8>>) -> Self {
        Self {
            input: mpsc::channel().1,
            send: tx,
            opened: Arc::new(AtomicBool::new(true)),
            owner: None,
            counters: Default::default(),
        }
    }
    pub fn readers(&self) -> usize {
        self.owner
            .as_ref()
            .map_or(1, |(hub, _)| hub.readers.lock().unwrap().len())
    }
    pub fn change_recording(&self, writer: Option<recording::Input>) -> Result<()> {
        let (hub, id) = self.owner.as_ref().context("采集源已断开")?;
        let mut readers = hub.readers.lock().unwrap();
        let sub = readers
            .iter_mut()
            .find(|r| r.id == *id)
            .context("当前会话已断开")?;
        sub.recorder = writer;
        Ok(())
    }
    pub fn take_losses(&self) -> (u64, u64) {
        (
            self.counters.dropped.swap(0, Ordering::Relaxed),
            self.counters.unseen_gaps.swap(0, Ordering::Relaxed),
        )
    }
    pub fn attach(
        c: Config,
        direction: usize,
        query: String,
        recorder: Option<recording::Input>,
        traffic: Traffic,
    ) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let (view, input) = mpsc::sync_channel(if c.mode == 4 { 256 } else { 2048 });
        let reader = Subscriber {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            view,
            stats: Default::default(),
            direction,
            query,
            recorder,
            sequence: 0,
            skipped: 0,
            traffic,
        };
        let shared = matches!(c.mode, 1 | 2 | 4);
        let mut sources = SOURCES.lock().unwrap();
        sources.retain(|(_, _, h)| h.upgrade().is_some_and(|hub| !hub.stopped()));
        if shared
            && let Some(hub) = sources.iter().find_map(|(m, n, h)| {
                if *m == c.mode && n.eq_ignore_ascii_case(&c.name) {
                    h.upgrade()
                } else {
                    None
                }
            })
        {
            return hub.subscribe(reader, input);
        }
        let (hub, commands) = Hub::new();
        let session = hub.subscribe(reader, input);
        if shared {
            sources.push((c.mode, c.name.clone(), Arc::downgrade(&hub)))
        }
        let lease = reserve(&c);
        let source = hub.clone();
        let start = thread::Builder::new()
            .name("TraceDesk source".into())
            .spawn(move || {
                let result = lease.and_then(|_guard| run(c, &source, commands));
                source.finish(result);
            });
        match start {
            Ok(join) => *hub.thread.lock().unwrap() = Some(join),
            Err(e) => hub.finish(Err(e.into())),
        }
        session
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let Some((hub, id)) = self.owner.take() else {
            return;
        };
        let last = {
            let mut sources = SOURCES.lock().unwrap();
            let mut readers = hub.readers.lock().unwrap();
            readers.retain(|r| r.id != id);
            if readers.is_empty() {
                hub.stopped.store(true, Ordering::Release);
                sources.retain(|(_, _, h)| !Weak::ptr_eq(h, &Arc::downgrade(&hub)));
                true
            } else {
                false
            }
        };
        if last && let Some(thread) = hub.thread.lock().unwrap().take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn add(
        hub: &Arc<Hub>,
        id: usize,
        direction: usize,
        record: Option<recording::Input>,
    ) -> Session {
        let (view, input) = mpsc::sync_channel(2);
        hub.subscribe(
            Subscriber {
                id,
                view,
                stats: Default::default(),
                direction,
                query: String::new(),
                recorder: record,
                sequence: 0,
                skipped: 0,
                traffic: Default::default(),
            },
            input,
        )
    }
    #[test]
    #[ignore = "125 seconds at 10000 packets per second to exercise real time-based rollover"]
    fn sustained_shared_recording() {
        const BATCHES: usize = 12500;
        const COUNT: usize = BATCHES * 100;
        let root = tempfile::tempdir().unwrap();
        let policy = recording::Policy {
            part_mib: 256,
            part_rows: 0,
            part_minutes: 1,
            durable: true,
            ..Default::default()
        };
        let mut rec =
            recording::Recorder::start(root.path(), 1, [true, false, false], policy).unwrap();
        let (source, _) = Hub::new();
        source.ready();
        let config = Config {
            mode: 1,
            name: format!("synthetic-subscription-{}", std::process::id()),
            ..Default::default()
        };
        SOURCES
            .lock()
            .unwrap()
            .push((config.mode, config.name.clone(), Arc::downgrade(&source)));
        let slow = add(&source, 0, 0, Some(rec.input()));
        let totals = Traffic::default();
        let fast = Session::attach(config.clone(), 0, String::new(), None, totals.clone());
        let rx_only = Session::attach(config, 1, String::new(), None, Default::default());
        assert_eq!(slow.readers(), 3);
        let mut packet = Packet::new("TracePairTap-Test", false, vec![0; 64]);
        let epoch = packet.time;
        let timer = Instant::now();
        let (mut seen, mut received) = (0, 0);
        for b in 0..BATCHES {
            let next = timer + Duration::from_millis(b as u64 * 10);
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                thread::sleep(wait)
            }
            for j in 0..100 {
                let i = b * 100 + j;
                packet.time = epoch + chrono::Duration::microseconds(i as i64 * 100);
                packet.rx = i % 2 == 1;
                packet.data[..8].copy_from_slice(&(i as u64).to_le_bytes());
                source.publish(packet.clone());
            }
            if b % 3 == 2 || b + 1 == BATCHES {
                for item in fast.input.try_iter() {
                    seen += 1;
                    assert_eq!(item.unwrap().id, seen as u64);
                }
                for item in rx_only.input.try_iter() {
                    received += 1;
                    assert!(item.unwrap().rx);
                }
            }
            assert!(!rec.done());
        }
        let stalled = slow.take_losses().0;
        assert_eq!(stalled, COUNT as u64 - 2);
        assert_eq!((seen, received), (COUNT, COUNT / 2));
        assert_eq!(totals.snapshot(None).packets, [COUNT as u64 / 2; 2]);
        assert_eq!(fast.take_losses(), (0, 0));
        assert_eq!(rx_only.take_losses(), (0, 0));
        drop(slow);
        drop(rx_only);
        drop(fast);
        assert!(source.stopped());
        rec.finish().unwrap();
        let paths: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "jsonl"))
            .collect();
        let ctl = crate::archive::Progress::default();
        let archive = crate::archive::Archive::open(paths, &ctl).unwrap();
        assert_eq!(archive.rows, COUNT);
        assert!(archive.parts() >= 3);
        assert_eq!(archive.parts(), archive.cached);
        let end = archive.range(COUNT - 1, 1, &ctl).unwrap();
        assert_eq!(end[0].id, COUNT as u64);
        assert_eq!(end[0].data, packet.data);
        assert_eq!(end[0].skipped, 0);
        println!(
            "SOAK {}",
            serde_json::json!({"seconds":timer.elapsed().as_secs_f64(),"recorded":archive.rows,"active_all":seen,"active_rx":received,"intentionally_stalled_skipped":stalled,"parts":archive.parts(),"cached":archive.cached,"writer_missed":rec.stats.snapshot()[3]})
        );
    }
    #[test]
    fn subscriber_isolation_and_cleanup() {
        let (hub, _) = Hub::new();
        let slow = add(&hub, 1, 0, None);
        let fast = add(&hub, 2, 1, None);
        assert_eq!(fast.readers(), 2);
        for i in 0..20 {
            let mut p = demo(i);
            p.lost = 1;
            hub.publish(p);
            if i % 2 == 1 {
                assert!(fast.input.try_recv().unwrap().unwrap().rx)
            }
        }
        assert_eq!(slow.take_losses(), (18, 18));
        assert_eq!(fast.take_losses(), (0, 10));
        for _ in 0..2 {
            let _ = slow.input.try_recv().unwrap();
        }
        hub.publish(demo(3));
        assert_eq!(slow.input.try_recv().unwrap().unwrap().skipped, 18);
        drop(fast);
        assert_eq!(slow.readers(), 1);
        assert!(!hub.stopped());
        drop(slow);
        assert!(hub.stopped());
    }
    #[test]
    fn writer_survives_blocked_view() {
        let folder = std::env::temp_dir().join(format!("td-flow-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let mut recorder =
            recording::Recorder::start(&folder, 1, [true, false, false], Default::default())
                .unwrap();
        let (hub, _) = Hub::new();
        let stalled = add(&hub, 1, 1, Some(recorder.input()));
        for i in 0..4000 {
            hub.publish(demo(i))
        }
        assert_eq!(stalled.take_losses(), (1998, 0));
        drop(stalled);
        recorder.finish().unwrap();
        let json = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .find(|p| p.extension().unwrap() == "jsonl")
            .unwrap();
        let data = load(&json).unwrap();
        assert_eq!(data.len(), 2000);
        assert!(data.iter().all(|p| p.rx));
        assert_eq!(data.last().unwrap().id, 2000);
        std::fs::remove_file(crate::archive::sidecar(&json)).unwrap();
        std::fs::remove_file(json).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }
    #[test]
    fn attaching_a_recorder_does_not_restart_monitoring() {
        let root = tempfile::tempdir().unwrap();
        let (hub, _) = Hub::new();
        let a = add(&hub, 1, 0, None);
        let b = add(&hub, 2, 2, None);
        hub.publish(demo(0));
        let mut rec =
            recording::Recorder::start(root.path(), 1, [true, false, false], Default::default())
                .unwrap();
        a.change_recording(Some(rec.input())).unwrap();
        hub.publish(demo(1));
        a.change_recording(None).unwrap();
        rec.finish().unwrap();
        hub.publish(demo(2));
        assert_eq!(b.input.try_iter().count(), 2);
        assert_eq!(rec.stats.snapshot()[0], 1);
        assert_eq!(a.readers(), 2);
        let file = std::fs::read_dir(root.path())
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .find(|p| p.extension().unwrap() == "jsonl")
            .unwrap();
        let data = load(&file).unwrap();
        assert!(data[0].rx);
        assert_eq!(data[0].data, demo(1).data);
    }
}
