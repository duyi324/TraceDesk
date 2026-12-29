mod ui;
use super::*;
use crate::lab::{self, Device, Runner, Suite};
use anyhow::{Result, ensure};
use std::io::Read;

struct Transfer {
    file: std::fs::File,
    size: u64,
    ack: u64,
    pending: Vec<u8>,
    next: u64,
    chunk: usize,
    gap: u64,
}
impl Transfer {
    fn start(path: &PathBuf, chunk: usize, gap: u64) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        ensure!(
            size > 0 && (1..=4096).contains(&chunk),
            "文件为空或分块设置无效"
        );
        Ok(Self {
            file,
            size,
            ack: 0,
            pending: vec![],
            next: 0,
            chunk,
            gap,
        })
    }
    fn poll(&mut self, now: u64) -> Result<Option<Vec<u8>>> {
        if !self.pending.is_empty() {
            ensure!(now < self.next, "串口写入超时");
            return Ok(None);
        }
        if self.ack >= self.size || now < self.next {
            return Ok(None);
        }
        self.pending
            .resize(self.chunk.min((self.size - self.ack) as usize), 0);
        self.file.read_exact(&mut self.pending)?;
        self.next = now + 60000;
        Ok(Some(self.pending.clone()))
    }
    fn written(&mut self, now: u64, data: &[u8]) {
        if self.pending == data {
            self.ack += data.len() as u64;
            self.pending.clear();
            self.next = now + self.gap;
        }
    }
}

pub(super) struct Lab {
    pub open: bool,
    pub offline: bool,
    suite: Suite,
    device: Option<Device>,
    test: Option<Runner>,
    started: Instant,
    page: usize,
    step: usize,
    rule: usize,
    group: Option<String>,
    transfer: Option<Transfer>,
    file: Option<PathBuf>,
    size: u64,
    sent: u64,
    chunk: usize,
    gap: u64,
    note: String,
    error: String,
    last_batch: u64,
    sent_batch: u64,
}
impl Default for Lab {
    fn default() -> Self {
        Self {
            open: false,
            offline: false,
            suite: Suite::default(),
            device: None,
            test: None,
            started: Instant::now(),
            page: 0,
            step: 0,
            rule: 0,
            group: None,
            transfer: None,
            file: None,
            size: 0,
            sent: 0,
            chunk: 512,
            gap: 10,
            note: String::new(),
            error: String::new(),
            last_batch: 0,
            sent_batch: 0,
        }
    }
}
impl Lab {
    pub(super) fn preview(&mut self, args: impl Fn(&str) -> bool) {
        if args("--lab-files") {
            self.page = 3
        }
        if args("--lab-rules") {
            self.page = 1
        }
        if args("--lab-report") {
            let mut runner = Runner::new(&self.suite, 0).unwrap();
            runner.cancel();
            runner.report = lab::run_offline(&self.suite).unwrap();
            self.test = Some(runner);
            self.page = 2;
        }
    }
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
    fn testing(&self) -> bool {
        self.test.as_ref().is_some_and(|r| !r.done())
    }
    pub(super) fn busy(&self) -> bool {
        self.testing() || self.transfer.is_some() || (!self.offline && self.device.is_some())
    }
    pub(super) fn halt(&mut self) {
        self.device = None;
        if let Some(test) = &mut self.test {
            test.cancel()
        }
        self.transfer = None;
    }
    fn fail(&mut self, err: anyhow::Error) {
        self.halt();
        self.error = format!("{err:#}");
        self.open = true;
    }
    fn enable(&mut self) -> Result<()> {
        ensure!(!self.suite.rules.is_empty(), "请至少设置一条规则");
        self.device = Some(Device::new(&self.suite.rules)?);
        self.sent_batch = 0;
        self.last_batch = self.now();
        self.error.clear();
        self.note = "规则已生效".into();
        Ok(())
    }
    fn begin(&mut self, target: &str, one: Option<usize>) -> Result<()> {
        let mut s = self.suite.clone();
        if let Some(i) = one {
            s.steps = vec![s.steps[i].clone()];
            s.rounds = 1;
        }
        let mut runner = Runner::new(&s, self.now())?;
        if self.offline {
            self.enable()?;
        }
        runner.report.target = target.to_owned();
        self.test = Some(runner);
        self.note.clear();
        self.error.clear();
        self.page = 2;
        Ok(())
    }
    pub(super) fn observe(&mut self, p: &Packet) {
        let now = self.now();
        if let Some(test) = &mut self.test {
            if p.rx {
                test.receive(now, &p.data)
            } else {
                test.written(now, &p.data)
            }
        }
        if let Some(file) = &mut self.transfer
            && !p.rx
        {
            file.written(now, &p.data);
            self.sent = file.ack;
            if file.ack == file.size {
                self.note = format!("文件已写入，共 {} 字节", file.size);
                self.transfer = None;
            }
        }
        if p.rx != self.offline
            && let Some(dev) = &mut self.device
            && let Err(e) = dev.feed(now, &p.data)
        {
            self.fail(e)
        }
    }
    fn next(&mut self) -> Result<Option<(bool, Vec<u8>)>> {
        let now = self.now();
        if let Some(bytes) = self.device.as_mut().and_then(|dev| dev.poll(now)) {
            if !self.offline {
                if now - self.last_batch >= 1000 {
                    self.last_batch = now;
                    self.sent_batch = 0
                }
                self.sent_batch += 1;
                ensure!(
                    self.sent_batch <= 100,
                    "每秒应答超过 100 次，已停止。请检查串口回环和规则"
                );
            }
            return Ok(Some((self.offline, bytes)));
        }
        if let Some(t) = &mut self.test
            && let Some(bytes) = t.poll(now)?
        {
            return Ok(Some((false, bytes)));
        }
        if let Some(f) = &mut self.transfer
            && let Some(bytes) = f.poll(now)?
        {
            return Ok(Some((false, bytes)));
        }
        Ok(None)
    }
}
impl Studio {
    pub(super) fn open_lab(&mut self) {
        self.next += 1;
        let mut d = Draft::new(Node {
            id: format!("sim/{}", self.next),
            name: "虚拟传感器".into(),
            port: "本机模拟器".into(),
            ..Default::default()
        });
        d.cfg.mode = 0;
        d.sync();
        let mut pane = Pane::new(self.next, d);
        pane.lab.offline = true;
        pane.lab.open = true;
        pane.start_simulator();
        self.panes.push(pane);
        self.layout.zoom = None;
    }
}
impl Pane {
    pub(super) fn start_simulator(&mut self) {
        self.running = true;
        self.error.clear();
        if let Err(e) = self.lab.enable() {
            self.lab.fail(e)
        }
    }
    pub(super) fn poll_lab(&mut self, q: &str) {
        for _ in 0..16 {
            if !self.running {
                break;
            }
            match self.lab.next() {
                Ok(Some((true, data))) => self.push(Packet::new("SIM", true, data), q),
                Ok(Some((false, data))) => self.send_serial(data),
                Ok(None) => break,
                Err(e) => {
                    self.lab.fail(e);
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_serial_assistants_exchange_framed_data_through_command_queues() {
        let port = |id| {
            let mut pane = Pane::new(id, Draft::new(demo_source()));
            pane.d.cfg.mode = 0;
            pane.running = true;
            let (tx, rx) = mpsc::sync_channel(16);
            pane.worker = Some(Session::mock(tx));
            (pane, rx)
        };
        let (mut host, requests) = port(1);
        let (mut device, replies) = port(2);
        for rule in &mut device.lab.suite.rules {
            rule.delay_ms = 0;
        }
        for step in &mut host.lab.suite.steps {
            step.wait_ms = 0;
        }
        device.lab.enable().unwrap();
        host.lab.begin("virtual peer", None).unwrap();
        let deliver = |from: &mut Pane, to: &mut Pane, data: Vec<u8>| {
            from.push(Packet::new("endpoint", false, data.clone()), "");
            for chunk in data.chunks(2) {
                to.push(Packet::new("endpoint", true, chunk.to_vec()), "")
            }
        };
        for _ in 0..3 {
            host.poll_lab("");
            let data = requests.try_recv().unwrap();
            deliver(&mut host, &mut device, data);
            device.poll_lab("");
            let data = replies.try_recv().unwrap();
            deliver(&mut device, &mut host, data);
        }
        assert_eq!(device.lab.device.as_ref().unwrap().hits, 3);
        assert!(host.lab.test.as_ref().unwrap().report.success());
        assert_eq!(device.counts, [host.counts[1], host.counts[0]]);
        host.stop();
        device.stop();
        assert!(requests.try_recv().is_err() && replies.try_recv().is_err());
    }
    #[test]
    fn loopback_feeds_regular_pane_and_stops() {
        let mut pane = Pane::new(1, Draft::new(demo_source()));
        pane.d.cfg.mode = 0;
        pane.lab.offline = true;
        pane.start_simulator();
        for r in &mut pane.lab.suite.rules {
            r.delay_ms = 0
        }
        for s in &mut pane.lab.suite.steps {
            s.wait_ms = 0
        }
        pane.lab.begin("SIM", None).unwrap();
        pane.poll_lab("");
        assert_eq!(pane.rows.len(), 6);
        assert!(pane.rows[1].rx && pane.lab.test.as_ref().unwrap().report.success());
        pane.stop();
        assert!(!pane.connected() && pane.lab.device.is_none());
    }
    #[test]
    fn file_progress_requires_matching_ack() {
        let path = PathBuf::from("Cargo.toml");
        let mut f = Transfer::start(&path, 21, 2).unwrap();
        let mut sent = vec![];
        let mut now = 0;
        while f.ack < f.size {
            let buf = f.poll(now).unwrap().unwrap();
            f.written(now, b"incorrect");
            assert!(f.poll(now).unwrap().is_none());
            f.written(now, &buf);
            sent.extend(buf);
            now += 2;
        }
        assert_eq!(sent, std::fs::read(path).unwrap());
    }
    #[test]
    fn external_responder_is_opt_in_and_clears_on_stop() {
        let mut l = Lab::default();
        l.suite.rules[0].delay_ms = 0;
        let rx = Packet::new("COM-test", true, b"TEMP?\r\n".to_vec());
        l.observe(&rx);
        assert!(l.next().unwrap().is_none());
        l.enable().unwrap();
        l.observe(&rx);
        assert_eq!(
            l.next().unwrap().unwrap(),
            (false, b"TEMP=22.1\r\n".to_vec())
        );
        let tx = Packet::new("COM-test", false, rx.data.clone());
        l.observe(&tx);
        assert!(l.next().unwrap().is_none());
        l.observe(&rx);
        l.halt();
        assert!(l.next().unwrap().is_none() && !l.busy());
    }
    #[test]
    fn lab_hotkeys_use_only_top_window() {
        let ctx = Context::default();
        let mut a = Pane::new(1, Draft::new(demo_source()));
        let mut b = Pane::new(2, Draft::new(demo_source()));
        for p in [&mut a, &mut b] {
            p.d.cfg.mode = 0;
            p.lab.offline = true;
            p.lab.open = true;
            p.start_simulator();
        }
        for frame in 0..4 {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 760.))),
                ..Default::default()
            };
            if frame == 3 {
                input.modifiers = Modifiers::ALT;
                input.events.push(Event::Key {
                    key: Key::Num2,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::ALT,
                });
            }
            let _ = ctx.run(input, |ctx| {
                a.lab_window(ctx);
                b.lab_window(ctx);
            });
        }
        assert_eq!(a.rows.len() + b.rows.len(), 1);
        assert_eq!(a.rows.front().or(b.rows.front()).unwrap().data, b"PING\r\n");
    }
}
