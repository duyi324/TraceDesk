use super::*;
#[derive(Default)]
pub(super) struct Replay {
    data: Vec<Packet>,
    at: Vec<f64>,
    position: usize,
    speed: usize,
    clock: f64,
    pub playing: bool,
    last: Option<Instant>,
    drag: Option<usize>,
}
const SPEED: [f64; 7] = [0.1, 0.25, 0.5, 1., 2., 5., 10.];
impl Replay {
    pub(super) fn capture_clock(&self) -> Option<chrono::DateTime<chrono::Local>> {
        if self.position == 0 || self.position >= self.data.len() {
            return None;
        }
        let i = self.position - 1;
        let elapsed = (self.clock - self.at[i]).clamp(0., self.at[i + 1] - self.at[i]);
        self.data[i]
            .time
            .checked_add_signed(chrono::Duration::microseconds((elapsed * 1e6) as i64))
    }
    fn new(data: Vec<Packet>) -> Self {
        let mut t = 0.;
        let at = (0..data.len())
            .map(|i| {
                if i > 0 {
                    let dt = data[i].time - data[i - 1].time;
                    t += dt.num_microseconds().unwrap_or(0).max(0) as f64 / 1e6;
                }
                t
            })
            .collect();
        Self {
            data,
            at,
            speed: 3,
            ..Default::default()
        }
    }
    fn pause(&mut self) {
        self.playing = false;
        self.last = None;
    }
}
impl Pane {
    pub(super) fn clear_data(&mut self) {
        self.reference = None;
        self.inspect = None;
        self.stream = Default::default();
        self.frames = Default::default();
        self.selected = None;
        self.rows.clear();
        self.shown.clear();
        self.line_indexes = Default::default();
        self.counts = [0; 2];
        self.traffic.clear();
        self.total = 0;
        self.bytes = 0;
        self.lost = 0;
        self.display_dropped = 0;
        self.rates.clear();
        self.trigger.clear();
        self.replay.drag = None;
        self.generation = self.generation.wrapping_add(1);
    }
    pub(super) fn load_record(&mut self, name: String, packets: Vec<Packet>) {
        self.record = Some(name);
        self.replay = Replay::new(packets);
        self.seek(self.replay.data.len());
    }
    fn seek(&mut self, n: usize) {
        self.replay.pause();
        self.clear_data();
        let n = n.min(self.replay.data.len());
        let q = self.d.q.trim().to_ascii_uppercase();
        let armed = self.trigger.armed;
        self.trigger.armed = false;
        for i in 0..n {
            self.push(self.replay.data[i].clone(), &q);
        }
        self.trigger.armed = armed;
        self.replay.position = n;
        self.replay.clock = if n == 0 { 0. } else { self.replay.at[n - 1] };
    }
    fn play(&mut self, now: Instant) {
        if self.replay.position == self.replay.data.len() {
            self.seek(0);
        }
        self.replay.last = Some(now);
        self.replay.playing = true;
    }
    pub(super) fn tick(&mut self, now: Instant) {
        if !self.replay.playing {
            return;
        }
        let r = &mut self.replay;
        if let Some(last) = r.last.replace(now) {
            r.clock += now.saturating_duration_since(last).as_secs_f64() * SPEED[r.speed];
        }
        let q = self.d.q.trim().to_ascii_uppercase();
        for _ in 0..512 {
            let r = &mut self.replay;
            if !r.playing || r.position == r.data.len() || r.at[r.position] > r.clock {
                break;
            }
            let p = r.data[r.position].clone();
            r.position += 1;
            self.push(p, &q);
        }
        if !self.replay.playing && self.replay.position > 0 {
            self.replay.clock = self.replay.at[self.replay.position - 1];
        }
        if self.replay.position == self.replay.data.len() {
            self.replay.clock = self.replay.at.last().copied().unwrap_or(0.);
            self.replay.pause()
        }
    }
    pub(super) fn replay_bar(&mut self, ui: &mut Ui) {
        let n = self.replay.data.len();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.replay.playing {
                    "暂停"
                } else if self.replay.position == n {
                    "重新播放"
                } else {
                    "播放"
                })
                .clicked()
            {
                if self.replay.playing {
                    self.replay.pause()
                } else {
                    self.play(Instant::now())
                }
            }
            if ui.button("回到开头").clicked() {
                self.seek(0);
            }
            if ui
                .add_enabled(self.replay.position < n, Button::new("下一条"))
                .clicked()
            {
                self.replay.pause();
                let i = self.replay.position;
                self.replay.position += 1;
                self.replay.clock = self.replay.at[i];
                self.push(
                    self.replay.data[i].clone(),
                    &self.d.q.trim().to_ascii_uppercase(),
                );
            }
            ComboBox::from_id_salt("speed")
                .width(61.)
                .selected_text(format!("{}×", SPEED[self.replay.speed]))
                .show_ui(ui, |ui| {
                    for (i, v) in SPEED.iter().enumerate() {
                        ui.selectable_value(&mut self.replay.speed, i, format!("{v}×"));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 165.).clamp(76., 410.);
            let mut pos = self.replay.drag.unwrap_or(self.replay.position);
            let slider = ui.add(Slider::new(&mut pos, 0..=n).show_value(false));
            if slider.dragged() {
                self.replay.pause();
                self.replay.drag = Some(pos);
            } else if slider.changed() || self.replay.drag.is_some() {
                self.replay.drag = None;
                self.seek(pos);
            }
            ui.monospace(format!(
                "{pos}/{n}   {:.3} / {:.3} s",
                self.replay.clock,
                self.replay.at.last().copied().unwrap_or(0.)
            ));
        });
    }
}

#[derive(Default)]
pub(super) struct Trigger {
    pub armed: bool,
    pub open: bool,
    dir: usize,
    kind: usize,
    input: String,
    needle: Vec<u8>,
    threshold: usize,
    action: usize,
    pub hits: VecDeque<u64>,
    last: Option<Packet>,
    error: String,
    folder: Option<PathBuf>,
    save: Option<std::thread::JoinHandle<anyhow::Result<PathBuf>>>,
    saved: String,
}
const CONDITIONS: [&str; 6] = [
    "包含 HEX",
    "包含文本",
    "长度至少",
    "Modbus CRC 错误",
    "与上一条间隔至少",
    "检测到丢帧",
];
impl Trigger {
    pub fn clear(&mut self) {
        self.last = None;
        self.hits.clear();
    }
    fn prepare(&mut self) -> anyhow::Result<()> {
        self.needle = match self.kind {
            0 | 1 => payload(&self.input, self.kind == 0)?,
            _ => vec![],
        };
        anyhow::ensure!(self.action != 2 || self.folder.is_some(), "请选择快照目录");
        anyhow::ensure!(
            !matches!(self.kind, 2 | 4) || self.threshold > 0,
            "阈值必须大于零"
        );
        self.error.clear();
        self.clear();
        self.armed = true;
        Ok(())
    }
    fn matches(&self, p: &Packet, prev: Option<&Packet>) -> bool {
        if !self.armed || (self.dir > 0 && (self.dir == 1) != p.rx) {
            return false;
        }
        match self.kind {
            0 | 1 => {
                !self.needle.is_empty()
                    && p.data.windows(self.needle.len()).any(|w| w == self.needle)
            }
            2 => p.data.len() >= self.threshold,
            3 => p.data.len() >= 4 && views::checksum(&p.data, 0xa001) != 0,
            4 => {
                prev.is_some_and(|a| (p.time - a.time).num_milliseconds() >= self.threshold as i64)
            }
            _ => p.lost > 0 || p.skipped > 0,
        }
    }
}
impl Pane {
    pub(super) fn check_trigger(&mut self) {
        let Some(p) = self.rows.back() else { return };
        let t = &mut self.trigger;
        if !t.matches(p, self.rows.iter().rev().nth(1)) {
            return;
        }
        t.hits.push_back(p.id);
        if t.hits.len() > 128 {
            t.hits.pop_front();
        }
        t.last = Some(p.clone());
        if t.action == 1 {
            t.armed = false;
            if self.record.is_some() {
                self.replay.pause();
            } else {
                self.stop();
            }
        } else if t.action == 2 {
            t.armed = false;
            let path = t.folder.as_ref().unwrap().join(format!(
                "trigger-{}-{}-{}.jsonl",
                self.id,
                p.id,
                chrono::Local::now().format("%Y%m%d-%H%M%S-%f")
            ));
            let rows: Vec<_> = self
                .rows
                .iter()
                .skip(self.rows.len().saturating_sub(100))
                .cloned()
                .collect();
            t.save = Some(std::thread::spawn(move || {
                use std::io::Write;
                let mut f = std::io::BufWriter::new(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)?,
                );
                for p in &rows {
                    write_json(&mut f, p)?;
                }
                f.flush()?;
                Ok(path)
            }));
        }
    }
    pub(super) fn trigger_button(&mut self, ui: &mut Ui) {
        let t = &mut self.trigger;
        if ui
            .selectable_label(t.armed, if t.armed { "触发中" } else { "触发" })
            .on_hover_text("按原始报文设置条件触发")
            .clicked()
        {
            t.open = true;
        }
        if let Some(last) = &t.last
            && ui
                .link(RichText::new(format!("命中 #{}", last.id)).color(c(0x995400)))
                .on_hover_text("打开最近命中的原始报文")
                .clicked()
        {
            self.inspect = Some(last.clone());
        }
    }
    pub(super) fn trigger_dialog(&mut self, ctx: &Context) {
        let t = &mut self.trigger;
        if let Some(job) = &t.save {
            if job.is_finished() {
                match t.save.take().unwrap().join() {
                    Ok(Ok(path)) => t.saved = path.display().to_string(),
                    Ok(Err(e)) => self.error = format!("保存触发快照失败 {e}"),
                    Err(_) => self.error = "快照线程异常退出".into(),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if !t.open {
            return;
        }
        let mut close = false;
        let pop = dialog(&format!("trigger-{}", self.id)).show(ctx, |ui| {
            ui.set_width(490.);
            ui.heading("条件触发");
            ui.weak("检查后续进入会话的原始报文，不受显示过滤和分帧影响。");
            ui.add_enabled_ui(!t.armed && t.save.is_none(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("方向");
                    for (i, label) in ["全部", "接收 RX", "发送 TX"].iter().enumerate() {
                        ui.selectable_value(&mut t.dir, i, *label);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("条件");
                    ComboBox::from_id_salt("condition")
                        .selected_text(CONDITIONS[t.kind])
                        .show_ui(ui, |ui| {
                            for (i, label) in CONDITIONS.iter().enumerate() {
                                ui.selectable_value(&mut t.kind, i, *label);
                            }
                        });
                    if t.kind <= 1 {
                        ui.add(
                            TextEdit::singleline(&mut t.input)
                                .desired_width(190.)
                                .hint_text(if t.kind == 0 { "AA 55" } else { "ERROR" }),
                        );
                    }
                    if t.kind == 2 || t.kind == 4 {
                        ui.add(DragValue::new(&mut t.threshold).range(1..=3600000));
                        ui.label(if t.kind == 2 { "字节" } else { "毫秒" });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("动作");
                    ui.selectable_value(&mut t.action, 0, "连续标记");
                    ui.selectable_value(
                        &mut t.action,
                        1,
                        if self.record.is_some() {
                            "暂停回放"
                        } else {
                            "停止会话"
                        },
                    );
                    ui.selectable_value(&mut t.action, 2, "保存一次快照");
                });
                if t.action == 2 {
                    ui.weak("保存命中报文及之前最多 99 条原始报文为 JSONL。");
                    if ui.button("选择快照目录…").clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        t.folder = Some(dir)
                    }
                    if let Some(dir) = &t.folder {
                        ui.label(dir.display().to_string());
                    }
                }
            });
            if !t.saved.is_empty() {
                ui.label(format!("上次保存  {}", t.saved));
            }
            if !t.error.is_empty() {
                ui.colored_label(RED, &t.error);
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.weak(format!(
                    "最近命中 {} 条 · 最多保留 128 个标记",
                    t.hits.len()
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            t.save.is_none(),
                            Button::new(if t.armed {
                                "停用条件"
                            } else {
                                "启用条件"
                            }),
                        )
                        .clicked()
                    {
                        if t.armed {
                            t.armed = false;
                        } else {
                            match t.prepare() {
                                Ok(()) => close = true,
                                Err(e) => t.error = e.to_string(),
                            }
                        }
                    }
                    close |= ui.button("关闭").clicked();
                });
            });
        });
        if pop.should_close() || close {
            t.open = false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn offline() -> Pane {
        let mut pane = Pane::new(1, Draft::new(demo_source()));
        let a = Packet::new("COM1", false, vec![1, 2]);
        let mut b = Packet::new("COM1", true, b"ERR".to_vec());
        b.time = a.time + chrono::Duration::milliseconds(100);
        let mut c = a.clone();
        c.time = a.time + chrono::Duration::milliseconds(300);
        pane.load_record("sample.jsonl".into(), vec![a, b, c]);
        pane
    }
    #[test]
    fn replay_speed_step_stop_and_seek() {
        let mut p = offline();
        assert_eq!(p.rows.len(), 3);
        assert_eq!(p.counts, [3, 4]);
        p.replay.speed = 4;
        let now = Instant::now();
        p.play(now);
        p.tick(now);
        assert_eq!(p.rows.len(), 1);
        p.tick(now + Duration::from_millis(51));
        assert_eq!(p.rows.len(), 2);
        p.stop();
        p.tick(now + Duration::from_secs(4));
        assert_eq!(p.total, 2);
        p.seek(0);
        assert_eq!(p.total, 0);
        p.seek(2);
        assert_eq!(p.counts, [3, 2]);
        p.play(now);
        p.tick(now + Duration::from_secs(1));
        assert_eq!(p.total, 3);
        assert!(!p.replay.playing && !p.running && p.worker.is_none());
    }
    #[test]
    fn trigger_stops_at_match_and_ignores_seeks() {
        let mut p = offline();
        p.trigger.kind = 1;
        p.trigger.input = "ERR".into();
        p.trigger.action = 1;
        p.trigger.dir = 1;
        p.trigger.prepare().unwrap();
        p.seek(3);
        assert!(p.trigger.hits.is_empty());
        let now = Instant::now();
        p.play(now);
        p.tick(now + Duration::from_secs(1));
        assert_eq!(p.trigger.hits, vec![2]);
        assert_eq!(p.rows.len(), 2);
        assert!(!p.replay.playing && !p.trigger.armed);
        assert_eq!(p.replay.clock, 0.1);
        p.play(now);
        p.tick(now + Duration::from_millis(10));
        assert_eq!(p.rows.len(), 2);
    }
    #[test]
    fn hex_crc_gap_and_loss() {
        let mut t = Trigger {
            input: "01 03".into(),
            ..Default::default()
        };
        t.prepare().unwrap();
        let mut p = Packet::new("test", true, vec![1, 3, 0, 0, 0, 10, 0xc5, 0xcd]);
        assert!(t.matches(&p, None));
        t.dir = 2;
        assert!(!t.matches(&p, None));
        t.dir = 0;
        t.kind = 3;
        assert!(!t.matches(&p, None));
        p.data[2] = 4;
        assert!(t.matches(&p, None));
        t.kind = 2;
        t.threshold = 9;
        assert!(!t.matches(&p, None));
        t.threshold = 8;
        assert!(t.matches(&p, None));
        t.kind = 4;
        let mut b = p.clone();
        b.time += chrono::Duration::milliseconds(9);
        assert!(t.matches(&b, Some(&p)));
        t.kind = 5;
        assert!(!t.matches(&p, None));
        p.lost = 1;
        assert!(t.matches(&p, None));
    }
    #[test]
    fn trigger_snapshot_is_reloadable() {
        let mut p = offline();
        p.trigger.kind = 1;
        p.trigger.input = "ERR".into();
        p.trigger.action = 2;
        p.trigger.folder = Some(std::env::temp_dir());
        p.trigger.prepare().unwrap();
        let now = Instant::now();
        p.play(now);
        p.tick(now + Duration::from_secs(1));
        let path = p.trigger.save.take().unwrap().join().unwrap().unwrap();
        let data = load(&path).unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[1].data, b"ERR");
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn offline_gap_uses_capture_time_without_flushing_during_pause() {
    let mut p = Pane::new(2, Draft::new(demo_source()));
    let a = Packet::new("test", true, vec![1]);
    let mut b = a.clone();
    b.time += chrono::Duration::milliseconds(5);
    p.load_record("short.jsonl".into(), vec![a, b]);
    p.d.rule.mode = 4;
    p.seek(1);
    let ctx = Context::default();
    p.frames
        .update(&p.rows, &p.d, &p.parsed, p.replay.capture_clock(), &ctx);
    assert!(p.frames.rows.is_empty());
    let now = Instant::now();
    p.play(now);
    p.tick(now + Duration::from_secs(1));
    p.frames
        .update(&p.rows, &p.d, &p.parsed, p.replay.capture_clock(), &ctx);
    assert_eq!(p.frames.rows[0].data, vec![1, 1]);
}
