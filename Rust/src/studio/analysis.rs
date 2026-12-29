use super::*;
use chrono::{DateTime, Local, NaiveTime};
use serde::{Deserialize, Serialize};

const METHODS: [&str; 7] = [
    "原始记录",
    "固定长度",
    "分隔符",
    "帧头帧尾",
    "时间间隔",
    "长度字段",
    "Modbus RTU",
];
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Rule {
    pub mode: usize,
    size: usize,
    head: String,
    tail: String,
    offset: usize,
    width: usize,
    big: bool,
    extra: i32,
    min: usize,
    max: usize,
    field: bool,
    at: usize,
    pattern: String,
    after: String,
    before: String,
    crc: usize,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            mode: 0,
            size: 16,
            head: "AA 55".into(),
            tail: "0D 0A".into(),
            offset: 2,
            width: 2,
            big: false,
            extra: 4,
            min: 0,
            max: 0,
            field: false,
            at: 0,
            pattern: String::new(),
            after: String::new(),
            before: String::new(),
            crc: 0,
        }
    }
}
#[derive(Default)]
pub(super) struct Parsed {
    head: Vec<u8>,
    tail: Vec<u8>,
    pattern: Vec<u8>,
    start: Option<NaiveTime>,
    end: Option<NaiveTime>,
}
fn time(s: &str) -> anyhow::Result<Option<NaiveTime>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(
        NaiveTime::parse_from_str(s.trim(), "%H:%M:%S%.f")
            .map_err(|_| anyhow::anyhow!("时间格式应为 HH:MM:SS 或 HH:MM:SS.sss"))?,
    ))
}
impl Rule {
    pub fn parse(&self) -> anyhow::Result<Parsed> {
        anyhow::ensure!(
            self.mode < METHODS.len()
                && (1..=65535).contains(&self.size)
                && self.offset <= 64
                && matches!(self.width, 1 | 2 | 4)
                && self.at <= 65535
                && self.crc <= 2,
            "参数超出范围"
        );
        anyhow::ensure!(
            self.max == 0 || self.min <= self.max,
            "最小长度不能大于最大长度"
        );
        let mut p = Parsed {
            start: time(&self.after)?,
            end: time(&self.before)?,
            ..Default::default()
        };
        if self.mode == 3 || (self.mode == 5 && !self.head.trim().is_empty()) {
            p.head = payload(&self.head, true)?
        }
        if matches!(self.mode, 2 | 3) {
            p.tail = payload(&self.tail, true)?
        }
        if self.field {
            p.pattern = payload(&self.pattern, true)?
        }
        anyhow::ensure!(
            p.head.len() <= 32 && p.tail.len() <= 32,
            "帧头或分隔符最长 32 字节"
        );
        anyhow::ensure!(
            self.mode != 5 || p.head.len() <= self.offset,
            "长度字段不能覆盖帧头"
        );
        Ok(p)
    }
    pub(super) fn filters(&self) -> bool {
        self.min != 0
            || self.max != 0
            || self.field
            || self.crc != 0
            || !self.after.is_empty()
            || !self.before.is_empty()
    }
    pub fn accepts(&self, parsed: &Parsed, p: &Packet) -> bool {
        let n = p.data.len();
        if n < self.min || (self.max > 0 && n > self.max) {
            return false;
        }
        if self.field
            && !p
                .data
                .get(self.at..)
                .is_some_and(|s| s.starts_with(&parsed.pattern))
        {
            return false;
        }
        let (a, b) = (parsed.start, parsed.end);
        if a.is_some() || b.is_some() {
            let t = p.time.time();
            let outside = if matches!((a,b),(Some(x),Some(y)) if x>y) {
                t < a.unwrap() && t > b.unwrap()
            } else {
                a.is_some_and(|x| t < x) || b.is_some_and(|y| t > y)
            };
            if outside {
                return false;
            }
        }
        self.crc == 0 || ((n >= 4 && views::checksum(&p.data, 0xa001) == 0) == (self.crc == 1))
    }
}
#[derive(Default)]
pub(super) struct Frames {
    pub rows: VecDeque<Packet>,
    pub shown: VecDeque<u64>,
    crc: [u16; 2],
    last: u64,
    seq: u64,
    bytes: usize,
    partial: [Vec<u8>; 2],
    last_time: [Option<DateTime<Local>>; 2],
    last_source: [String; 2],
    pub dropped: usize,
}
impl Frames {
    pub fn pending(&self, raw: &VecDeque<Packet>) -> bool {
        raw.back().is_some_and(|p| p.id > self.last)
    }
    fn emit(&mut self, index: usize, d: &Draft, parsed: &Parsed, q: &str) {
        let data = std::mem::take(&mut self.partial[index]);
        if data.is_empty() {
            return;
        }
        self.seq += 1;
        let p = Packet {
            id: self.seq,
            rx: index == 0,
            source: self.last_source[index].clone(),
            time: self.last_time[index].unwrap(),
            len: data.len() as u32,
            data,
            lost: 0,
            skipped: 0,
        };
        self.bytes += p.data.len();
        if p.matches(d.dir, q) && d.rule.accepts(parsed, &p) {
            self.shown.push_back(p.id)
        }
        self.rows.push_back(p);
        while self.rows.len() > MAX || self.bytes > 32 * 1024 * 1024 {
            let old = self.rows.pop_front().unwrap();
            self.bytes -= old.data.len();
            if self.shown.front() == Some(&old.id) {
                self.shown.pop_front();
            }
        }
    }
    fn feed(&mut self, p: &Packet, d: &Draft, parsed: &Parsed, q: &str) {
        let i = (!p.rx) as usize;
        let rule = &d.rule;
        if p.lost > 0 || p.skipped > 0 {
            self.break_stream();
        }
        if self.last_source[i] != p.source {
            self.partial[i].clear();
            self.last_source[i].clone_from(&p.source);
        }
        if rule.mode == 6
            && self.last_time[i]
                .is_some_and(|t| (p.time - t).num_milliseconds() >= rule.size as i64)
            && !self.partial[i].is_empty()
        {
            self.partial[i].clear();
            self.dropped += 1;
        }
        if rule.mode == 4
            && self.last_time[i]
                .is_some_and(|t| (p.time - t).num_milliseconds() >= rule.size as i64 || p.time < t)
        {
            self.emit(i, d, parsed, q)
        }
        self.last_time[i] = Some(p.time);
        for &byte in &p.data {
            let buf = &mut self.partial[i];
            if buf.len() == 65535 {
                buf.clear();
                self.dropped += 1;
            }
            buf.push(byte);
            if !parsed.head.is_empty() && buf.len() <= parsed.head.len() {
                while !parsed.head.starts_with(buf) {
                    buf.remove(0);
                }
                continue;
            }
            if rule.mode == 6 {
                if buf.len() == 1 {
                    self.crc[i] = 0xffff;
                }
                self.crc[i] ^= u16::from(byte);
                for _ in 0..8 {
                    self.crc[i] = if self.crc[i] & 1 == 1 {
                        (self.crc[i] >> 1) ^ 0xa001
                    } else {
                        self.crc[i] >> 1
                    };
                }
                if buf.len() >= 4 && self.crc[i] == 0 {
                    self.emit(i, d, parsed, q);
                } else if buf.len() >= 256 {
                    buf.clear();
                    self.dropped += 1;
                }
                continue;
            }
            let done = match rule.mode {
                1 => buf.len() == rule.size,
                2 | 3 => {
                    buf.len() >= parsed.head.len() + parsed.tail.len()
                        && buf.ends_with(&parsed.tail)
                }
                5 if buf.len() >= rule.offset + rule.width => {
                    let field = &buf[rule.offset..rule.offset + rule.width];
                    let mut n = 0i64;
                    for k in 0..rule.width {
                        n = n * 256 + field[if rule.big { k } else { rule.width - k - 1 }] as i64;
                    }
                    n += rule.extra as i64;
                    if n < (rule.offset + rule.width) as i64 || n > 65535 {
                        buf.clear();
                        self.dropped += 1;
                        false
                    } else {
                        buf.len() == n as usize
                    }
                }
                _ => false,
            };
            if done {
                self.emit(i, d, parsed, q);
            }
        }
        if p.len as usize > p.data.len() {
            self.break_stream();
        }
        self.last = p.id;
    }
    pub fn break_stream(&mut self) {
        for b in &mut self.partial {
            if !b.is_empty() {
                self.dropped += 1;
                b.clear();
            }
        }
    }
    pub fn update(
        &mut self,
        raw: &VecDeque<Packet>,
        d: &Draft,
        parsed: &Parsed,
        clock: Option<DateTime<Local>>,
        ctx: &Context,
    ) {
        let q = d.q.trim().to_ascii_uppercase();
        let first = raw.front().map_or(0, |p| p.id);
        if first > self.last + 1 {
            self.break_stream();
        }
        let from = (self.last + 1).saturating_sub(first) as usize;
        let begin = Instant::now();
        for p in raw.range(from.min(raw.len())..) {
            self.feed(p, d, parsed, &q);
            if begin.elapsed() >= Duration::from_millis(3) {
                ctx.request_repaint();
                return;
            }
        }
        if d.rule.mode == 4 {
            for i in 0..2 {
                if self.partial[i].is_empty() {
                    continue;
                }
                let delay = clock.map_or(0, |now| {
                    d.rule.size as i64 - (now - self.last_time[i].unwrap()).num_milliseconds()
                });
                if delay <= 0 {
                    self.emit(i, d, parsed, &q)
                } else {
                    ctx.request_repaint_after(Duration::from_millis(delay as u64));
                }
            }
        }
    }
}
impl Pane {
    pub(super) fn analysis_dialog(&mut self, ctx: &Context) {
        let Some(edit) = &mut self.edit_rule else {
            return;
        };
        let (mut apply, mut close) = (false, false);
        let result = dialog(&format!("rules{}", self.id)).show(ctx, |ui| {
            ui.set_width(525.);
            ui.heading("分帧与过滤");
            ui.colored_label(
                DIM,
                "先按方向独立组帧，再筛选和导出。原始记录与录制文件保持不变。",
            );
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                for (i, label) in METHODS.iter().enumerate() {
                    ui.selectable_value(&mut edit.mode, i, *label);
                }
            });
            ui.add_space(5.);
            if edit.mode == 6 {
                ui.weak("按 CRC16 识别帧尾，空闲超时丢弃未完成的帧。检查损坏帧请切换到原始记录。");
            }
            if matches!(edit.mode, 1 | 4 | 6) {
                ui.horizontal(|ui| {
                    ui.label(if edit.mode == 1 {
                        "帧长 · 字节"
                    } else {
                        "空闲间隔 · 毫秒"
                    });
                    ui.add(DragValue::new(&mut edit.size).range(1..=65535));
                });
            }
            if matches!(edit.mode, 3 | 5) {
                ui.horizontal(|ui| {
                    ui.label("帧头 HEX");
                    ui.text_edit_singleline(&mut edit.head);
                    if edit.mode == 5 {
                        ui.weak("可留空");
                    }
                });
            }
            if matches!(edit.mode, 2 | 3) {
                ui.horizontal(|ui| {
                    ui.label("结束符 HEX");
                    ui.text_edit_singleline(&mut edit.tail);
                    ui.weak("保留结束符");
                });
            }
            if edit.mode == 5 {
                ui.horizontal(|ui| {
                    ui.label("字段偏移");
                    ui.add(DragValue::new(&mut edit.offset).range(0..=64));
                    for w in [1, 2, 4] {
                        ui.selectable_value(&mut edit.width, w, format!("{w} B"));
                    }
                    ui.selectable_value(&mut edit.big, false, "小端");
                    ui.selectable_value(&mut edit.big, true, "大端");
                });
                ui.horizontal(|ui| {
                    ui.label("总帧长 = 字段值 +");
                    ui.add(DragValue::new(&mut edit.extra).range(-65535..=65535));
                    ui.weak("偏移从 0 开始，长度包含头尾");
                });
            }
            ui.separator();
            ui.label(RichText::new("高级过滤").strong());
            ui.horizontal(|ui| {
                ui.label("长度范围");
                ui.add(DragValue::new(&mut edit.min).range(0..=65535));
                ui.label("至");
                ui.add(DragValue::new(&mut edit.max).range(0..=65535));
                ui.weak("字节，最大值 0 表示不限");
            });
            ui.horizontal(|ui| {
                ui.label("本地时间");
                for s in [&mut edit.after, &mut edit.before] {
                    ui.add(
                        TextEdit::singleline(s)
                            .desired_width(116.)
                            .hint_text("HH:MM:SS.sss"),
                    );
                }
                ui.weak("可留空或跨午夜");
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut edit.field, "字段匹配");
                ui.add_enabled_ui(edit.field, |ui| {
                    ui.label("偏移");
                    ui.add(DragValue::new(&mut edit.at).range(0..=65535));
                    ui.label("HEX");
                    ui.add(
                        TextEdit::singleline(&mut edit.pattern)
                            .desired_width(178.)
                            .hint_text("01 03"),
                    );
                });
            });
            ui.horizontal(|ui| {
                ui.label("Modbus CRC16");
                for (i, name) in ["全部", "通过", "未通过"].iter().enumerate() {
                    ui.selectable_value(&mut edit.crc, i, *name);
                }
            });
            let valid = edit.parse();
            if let Err(e) = &valid {
                ui.colored_label(RED, e.to_string());
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("恢复原始记录").clicked() {
                    *edit = Rule::default();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(valid.is_ok(), |ui| apply = action(ui, "应用", true));
                    close = action(ui, "取消", false);
                });
            });
        });
        if apply {
            self.d.rule = self.edit_rule.take().unwrap();
            self.line_indexes = Default::default();
            self.parsed = self.d.rule.parse().unwrap();
            self.frames = Default::default();
            self.stream = Default::default();
            self.reference = None;
            self.selected = None;
            let q = self.d.q.trim().to_ascii_uppercase();
            self.shown = self
                .rows
                .iter()
                .filter(|p| p.matches(self.d.dir, &q) && self.d.rule.accepts(&self.parsed, p))
                .map(|p| p.id)
                .collect();
        } else if close || result.should_close() {
            self.edit_rule = None;
        }
    }
    pub(super) fn rule_label(&self) -> String {
        let mut s = if self.d.rule.mode == 0 {
            "分帧".to_string()
        } else {
            METHODS[self.d.rule.mode].into()
        };
        if self.d.rule.filters() {
            s.push_str(" · 已过滤")
        } else if self.d.rule.mode == 0 {
            s.push_str(" / 过滤")
        }
        s
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn records(rule: Rule, parts: &[(bool, &[u8])]) -> Frames {
        let mut d = Draft::new(demo_source());
        d.rule = rule;
        let parsed = d.rule.parse().unwrap();
        let mut state = Frames::default();
        let now = Local::now();
        for (i, (rx, b)) in parts.iter().enumerate() {
            let mut p = Packet::new("test", *rx, b.to_vec());
            p.id = i as u64 + 1;
            p.time = now + chrono::Duration::milliseconds(i as i64 * 3);
            state.feed(&p, &d, &parsed, "");
        }
        state
    }
    #[test]
    fn directions_and_partial_frames() {
        let f = records(
            Rule {
                mode: 1,
                size: 3,
                ..Default::default()
            },
            &[(true, b"a"), (false, b"XYZ"), (true, b"bcdef")],
        );
        assert_eq!(f.rows.len(), 3);
        assert_eq!(f.rows[0].data, b"XYZ");
        assert!(!f.rows[0].rx);
        assert_eq!(f.rows[1].data, b"abc");
        assert_eq!(f.rows[2].data, b"def");
    }
    #[test]
    fn markers_length_and_gap() {
        let f = records(
            Rule {
                mode: 3,
                ..Default::default()
            },
            &[(true, &[0, 1, 0xaa]), (true, &[0x55, 9, 13]), (true, &[10])],
        );
        assert_eq!(f.rows[0].data, [0xaa, 0x55, 9, 13, 10]);
        let f = records(
            Rule {
                mode: 2,
                ..Default::default()
            },
            &[(true, b"a\r"), (true, b"\nb\r\n")],
        );
        assert_eq!(f.rows.len(), 2);
        let f = records(
            Rule {
                mode: 5,
                ..Default::default()
            },
            &[
                (true, &[0xaa, 0x55, 2, 0, 1]),
                (true, &[2, 0xaa, 0x55, 0, 0]),
            ],
        );
        assert_eq!(f.rows[0].len, 6);
        assert_eq!(f.rows[1].len, 4);
        let f = records(
            Rule {
                mode: 4,
                size: 6,
                ..Default::default()
            },
            &[(true, b"one"), (false, b"two"), (true, b"three")],
        );
        assert_eq!(f.rows[0].data, b"one");
    }
    #[test]
    fn rtu_crc_and_filters() {
        let data = [1, 3, 0, 0, 0, 10, 0xc5, 0xcd];
        let f = records(
            Rule {
                mode: 6,
                crc: 1,
                ..Default::default()
            },
            &[(true, &data[..4]), (true, &data[4..]), (true, &data)],
        );
        assert_eq!(f.shown.len(), 2);
        let mut rule = Rule {
            field: true,
            at: 1,
            pattern: "03 00".to_string(),
            min: 8,
            max: 8,
            after: "00:00:00".into(),
            before: "23:59:59.999999999".into(),
            ..Default::default()
        };
        let parsed = rule.parse().unwrap();
        assert!(rule.accepts(&parsed, &f.rows[0]));
        rule.at = 9;
        assert!(!rule.accepts(&parsed, &f.rows[0]));
        rule.max = 7;
        assert!(rule.parse().is_err());
    }
    #[test]
    fn filtered_export_preserves_original() {
        let mut p = Pane::new(1, Draft::new(demo_source()));
        p.d.rule = Rule {
            mode: 1,
            size: 2,
            at: 0,
            field: true,
            pattern: "41".into(),
            ..Default::default()
        };
        p.parsed = p.d.rule.parse().unwrap();
        p.push(Packet::new("test", true, b"ABCDAE".to_vec()), "");
        p.frames
            .update(&p.rows, &p.d, &p.parsed, None, &Context::default());
        let file =
            std::env::temp_dir().join(format!("TraceDesk-analysis-{}.bin", std::process::id()));
        save(
            &file,
            4,
            p.frames
                .shown
                .iter()
                .map(|i| &p.frames.rows[*i as usize - 1]),
        )
        .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"ABAE");
        std::fs::remove_file(file).unwrap();
        assert_eq!(p.rows[0].data, b"ABCDAE");
    }
}
