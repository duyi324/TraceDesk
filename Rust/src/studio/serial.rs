use super::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
const TYPES: [&str; 7] = ["U8", "I8", "U16", "I16", "U32", "I32", "F32"];
const COLORS: [Color32; 8] = [
    BLUE,
    TEAL,
    c(0xe67c21),
    c(0x8255cb),
    c(0xd84775),
    c(0x1587bb),
    c(0x697b26),
    c(0xa35037),
];
const MODES_UI: [&str; 4] = ["文本分列", "定长二进制", "Modbus RTU", "仅原始数据"];
#[derive(Clone, Serialize, Deserialize)]
struct Field {
    name: String,
    unit: String,
    index: usize,
    kind: usize,
    factor: f64,
    offset: f64,
}
impl Field {
    fn new(index: usize) -> Self {
        Self {
            name: format!("CH{}", index + 1),
            unit: String::new(),
            index,
            kind: 2,
            factor: 1.,
            offset: 0.,
        }
    }
    fn width(&self) -> usize {
        [1, 1, 2, 2, 4, 4, 4][self.kind]
    }
    fn decode(&self, data: &[u8], le: bool) -> Option<f64> {
        let b = data.get(self.index..self.index + self.width())?;
        let n = if le {
            b.iter().rev().fold(0u32, |x, &b| (x << 8) | b as u32)
        } else {
            b.iter().fold(0u32, |x, &b| (x << 8) | b as u32)
        };
        Some(match self.kind {
            1 => n as i8 as f64,
            3 => n as i16 as f64,
            5 => n as i32 as f64,
            6 => f32::from_bits(n) as f64,
            _ => n as f64,
        })
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Protocol {
    mode: usize,
    delim: usize,
    end: usize,
    header: String,
    size: usize,
    le: bool,
    check: usize,
    fields: Vec<Field>,
    #[serde(skip)]
    note: String,
}
impl Default for Protocol {
    fn default() -> Self {
        Self {
            mode: 0,
            delim: 0,
            end: 0,
            header: "AA 55".into(),
            size: 8,
            le: true,
            check: 0,
            fields: (0..3).map(Field::new).collect(),
            note: String::new(),
        }
    }
}
impl Protocol {
    pub fn raw() -> Self {
        Self {
            mode: 3,
            ..Default::default()
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.mode > 3
            || self.delim > 4
            || self.end > 2
            || self.check > 3
            || !(1..=4096).contains(&self.size)
            || self.fields.is_empty()
            || self.fields.len() > 8
            || self.header.len() > 200
        {
            return Err("无效协议配置".into());
        }
        let overhead = [0, 1, 1, 2][self.check];
        for f in &self.fields {
            if f.kind >= TYPES.len()
                || f.index >= 4096
                || f.name.trim().is_empty()
                || f.name.len() > 64
                || f.unit.len() > 32
                || !f.factor.is_finite()
                || !f.offset.is_finite()
            {
                return Err("请检查通道名称、索引与系数".into());
            }
            if self.mode == 1 && f.index + f.width() + overhead > self.size {
                return Err(format!("{} 超出帧长或覆盖校验位", f.name));
            }
        }
        if self.mode == 0 && self.delim == 2 && self.end == 2 {
            return Err("分隔符和行尾不能同时使用分号".into());
        }
        if self.mode == 1 && !self.header.trim().is_empty() {
            let prefix = payload(&self.header, true).map_err(|e| e.to_string())?;
            if prefix.len() + overhead >= self.size {
                return Err("帧头和校验占用全部帧长".into());
            }
        }
        Ok(())
    }
    fn config(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("协议解析").strong().color(TEXT));
            for (i, label) in MODES_UI.iter().enumerate() {
                if ui.selectable_value(&mut self.mode, i, *label).changed() && i == 1 {
                    for (j, f) in self.fields.iter_mut().enumerate() {
                        f.index = 2 + j * 2
                    }
                    self.size = 2 + 2 * self.fields.len();
                }
            }
            if ui.button("导入").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("协议", &["json"])
                    .pick_file()
                {
                    let read = || -> anyhow::Result<Self> {
                        anyhow::ensure!(std::fs::metadata(&path)?.len() <= 65536, "协议文件过大");
                        let p: Self = serde_json::from_slice(&std::fs::read(path)?)?;
                        p.validate().map_err(anyhow::Error::msg)?;
                        Ok(p)
                    };
                    match read() {
                        Ok(p) => *self = p,
                        Err(e) => self.note = e.to_string(),
                    }
                }
            }
            if ui
                .add_enabled(self.validate().is_ok(), Button::new("保存协议"))
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("protocol.json")
                    .save_file()
                {
                    self.note = match std::fs::write(path, serde_json::to_vec_pretty(self).unwrap())
                    {
                        Ok(()) => "已保存".into(),
                        Err(e) => e.to_string(),
                    }
                }
            }
        });
        if !self.note.is_empty() {
            ui.weak(&self.note);
        }
        match self.mode {
            0 => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("分隔符");
                    choice(
                        ui,
                        "sep",
                        &mut self.delim,
                        &["逗号", "空白", "分号", "Tab", "竖线"],
                        70.,
                    );
                    ui.label("行尾");
                    choice(ui, "end", &mut self.end, &["LF / CRLF", "CR", "分号"], 92.);
                    ui.weak("例如 23.5,45,12 或 T=23.5,H=45,V=12");
                });
            }
            1 => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("帧头 HEX");
                    ui.add(
                        TextEdit::singleline(&mut self.header)
                            .desired_width(84.)
                            .hint_text("可留空")
                            .char_limit(80),
                    );
                    ui.label("整帧字节");
                    ui.add(DragValue::new(&mut self.size).range(1..=4096));
                    ui.selectable_value(&mut self.le, true, "小端");
                    ui.selectable_value(&mut self.le, false, "大端");
                    ui.label("尾校验");
                    choice(
                        ui,
                        "crc",
                        &mut self.check,
                        &["无", "SUM8", "XOR8", "CRC16 Modbus"],
                        130.,
                    );
                });
                ui.weak("偏移从帧头第 0 字节计，校验包含帧头，CRC 低字节在前。");
            }
            2 => {
                ui.weak("解析 01–06、0F、10 的从站响应及异常响应，自动处理分包、粘包及 CRC。索引为寄存器或位序号。");
            }
            _ => {
                ui.weak("仅显示原始收发数据，随时可在设置中开启解析。");
                return;
            }
        }
        Grid::new("columns")
            .num_columns(7)
            .spacing(vec2(9., 5.))
            .show(ui, |ui| {
                for h in [
                    "通道",
                    if self.mode == 1 {
                        "字节偏移"
                    } else {
                        "索引 · 从 0 开始"
                    },
                    "类型",
                    "倍率",
                    "加值",
                    "单位",
                    "",
                ] {
                    ui.weak(h);
                }
                ui.end_row();
                let mut remove = None;
                let n = self.fields.len();
                for (i, f) in self.fields.iter_mut().enumerate() {
                    ui.push_id(("name", i), |ui| {
                        ui.add(
                            TextEdit::singleline(&mut f.name)
                                .desired_width(99.)
                                .char_limit(18)
                                .text_color(COLORS[i]),
                        );
                    });
                    ui.add(DragValue::new(&mut f.index).range(0..=4095));
                    if self.mode == 1 {
                        choice(ui, i, &mut f.kind, &TYPES, 66.)
                    } else {
                        ui.label(if self.mode == 2 {
                            "无符号"
                        } else {
                            "数值"
                        });
                    }
                    ui.add(DragValue::new(&mut f.factor).speed(0.01).max_decimals(8));
                    ui.add(DragValue::new(&mut f.offset).speed(0.1));
                    ui.add(
                        TextEdit::singleline(&mut f.unit)
                            .desired_width(60.)
                            .char_limit(10),
                    );
                    if ui.add_enabled(n > 1, Button::new("移除")).clicked() {
                        remove = Some(i)
                    }
                    ui.end_row();
                }
                if let Some(i) = remove {
                    self.fields.remove(i);
                }
            });
        if ui
            .add_enabled(self.fields.len() < 8, Button::new("+ 添加通道"))
            .clicked()
        {
            let mut f = Field::new(self.fields.len());
            if self.mode == 1 {
                f.index = self
                    .fields
                    .iter()
                    .map(|f| f.index + f.width())
                    .max()
                    .unwrap_or(0);
                self.size = (f.index + 2 + [0, 1, 1, 2][self.check]).min(4096)
            }
            self.fields.push(f)
        }
        if let Err(e) = self.validate() {
            ui.colored_label(RED, e);
        }
    }
}
fn choice(ui: &mut Ui, id: impl std::hash::Hash, val: &mut usize, opts: &[&str], width: f32) {
    ComboBox::from_id_salt(id)
        .width(width)
        .show_index(ui, val, opts.len(), |k| opts[k]);
}
pub(super) fn settings(ui: &mut Ui, c: &mut Config) {
    Frame::new()
        .inner_margin(10)
        .fill(BG)
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label("波特率");
                ui.add(
                    TextEdit::singleline(&mut c.baud)
                        .desired_width(73.)
                        .char_limit(9),
                );
                ui.menu_button("常用", |ui| {
                    for rate in [
                        "1200", "2400", "4800", "9600", "19200", "38400", "57600", "115200",
                        "230400", "460800", "921600", "1000000", "2000000",
                    ] {
                        if ui.button(rate).clicked() {
                            c.baud = rate.into();
                            ui.close_menu()
                        }
                    }
                });
                ui.label("数据位");
                choice(ui, "bits", &mut c.bits, &["5", "6", "7", "8"], 45.);
                ui.label("校验");
                choice(ui, "parity", &mut c.parity, &["无", "奇", "偶"], 47.);
                ui.label("停止位");
                choice(ui, "stop", &mut c.stop, &["1", "2"], 45.);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("流控");
                choice(
                    ui,
                    "flow",
                    &mut c.flow,
                    &["无", "RTS / CTS", "XON / XOFF"],
                    110.,
                );
                for (label, flag) in [("DTR", &mut c.dtr), ("RTS", &mut c.rts)] {
                    ui.label(label);
                    ui.add_enabled_ui(label != "RTS" || c.flow != 1, |ui| {
                        let mut v = match *flag {
                            None => 0,
                            Some(true) => 1,
                            _ => 2,
                        };
                        choice(ui, label, &mut v, &["默认", "置位", "清除"], 66.);
                        *flag = [None, Some(true), Some(false)][v];
                    });
                }
                ui.weak("连接时独占端口");
            });
            if c.baud.parse::<u32>().unwrap_or_default() == 0 {
                ui.colored_label(RED, "请输入正整数波特率");
            }
        });
}
#[derive(Clone)]
struct Sample {
    at: String,
    seq: u64,
    values: Vec<Option<f64>>,
    desc: String,
}
#[derive(Default)]
struct Parser {
    buf: VecDeque<u8>,
    seq: u64,
    bad: u64,
    skip: bool,
    rows: VecDeque<Sample>,
}
impl Parser {
    fn accept(&mut self, p: &Protocol, at: &Packet, nums: Vec<Option<f64>>, desc: String) {
        let values: Vec<_> = p
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
                nums.get(if p.mode == 1 { i } else { f.index })
                    .copied()
                    .flatten()
                    .map(|x| x * f.factor + f.offset)
                    .filter(|v| v.is_finite() && v.abs() <= 1e100)
            })
            .collect();
        if p.mode != 2 && values.iter().all(Option::is_none) {
            self.bad += 1;
            return;
        }
        self.seq += 1;
        self.rows.push_back(Sample {
            at: at.time.format("%H:%M:%S%.3f").to_string(),
            seq: self.seq,
            values,
            desc,
        });
        if self.rows.len() > 4096 {
            self.rows.pop_front();
        }
    }
    fn push(&mut self, p: &Protocol, at: &Packet) {
        if p.mode == 3 {
            return;
        }
        if p.mode == 0 {
            let end = [10, 13, 59][p.end];
            for &v in &at.data {
                if v != end {
                    if self.buf.len() >= 8192 {
                        self.skip = true;
                        self.buf.clear()
                    }
                    if !self.skip {
                        self.buf.push_back(v)
                    }
                    continue;
                }
                if self.skip {
                    self.skip = false;
                    self.bad += 1;
                    continue;
                }
                let s = String::from_utf8_lossy(self.buf.make_contiguous())
                    .trim()
                    .to_string();
                self.buf.clear();
                if s.is_empty() {
                    continue;
                }
                let number = |x: &str| x.rsplit(['=', ':']).next()?.trim().parse::<f64>().ok();
                let values = if p.delim == 1 {
                    s.split_whitespace().map(number).collect()
                } else {
                    s.split([',', ' ', ';', '\t', '|'][p.delim])
                        .map(number)
                        .collect()
                };
                self.accept(p, at, values, s.chars().take(150).collect());
            }
            return;
        }
        self.buf.extend(&at.data);
        let prefix = if p.mode == 1 {
            payload(&p.header, true).unwrap_or_default()
        } else {
            vec![]
        };
        loop {
            let len = if p.mode == 1 {
                if self.buf.len() < p.size {
                    break;
                }
                if !self
                    .buf
                    .iter()
                    .take(prefix.len())
                    .copied()
                    .eq(prefix.iter().copied())
                {
                    self.buf.pop_front();
                    self.bad += 1;
                    continue;
                }
                p.size
            } else {
                if self.buf.len() < 3 {
                    break;
                }
                let n = match self.buf[1] {
                    1..=4 if (1..=250).contains(&self.buf[2]) => 5 + self.buf[2] as usize,
                    5 | 6 | 15 | 16 => 8,
                    129..=132 | 133 | 134 | 143 | 144 => 5,
                    _ => {
                        self.bad += 1;
                        self.buf.pop_front();
                        continue;
                    }
                };
                if self.buf.len() < n {
                    // Detect a complete valid response behind a corrupt length byte.
                    let bytes = self.buf.make_contiguous();
                    let offset = (1..bytes.len().saturating_sub(4)).find(|&k| {
                        let b = &bytes[k..];
                        let size = match b[1] {
                            1..=4 => 5 + b[2] as usize,
                            5 | 6 | 15 | 16 => 8,
                            129..=134 | 143 | 144 => 5,
                            _ => return false,
                        };
                        b.len() >= size && views::checksum(&b[..size], 0xa001) == 0
                    });
                    if let Some(k) = offset {
                        self.bad += 1;
                        self.buf.drain(..k);
                        continue;
                    }
                    break;
                }
                n
            };
            let data = &self.buf.make_contiguous()[..len];
            let ok = match if p.mode == 2 { 3 } else { p.check } {
                1 => data[..len - 1].iter().fold(0u8, |a, b| a.wrapping_add(*b)) == data[len - 1],
                2 => data[..len - 1].iter().fold(0u8, |a, b| a ^ b) == data[len - 1],
                3 => views::checksum(data, 0xa001) == 0,
                _ => true,
            };
            if !ok {
                self.bad += 1;
                self.buf.drain(
                    ..if p.mode == 1 && prefix.is_empty() {
                        len
                    } else {
                        1
                    },
                );
                continue;
            }
            let (nums, desc) = if p.mode == 1 {
                (
                    p.fields.iter().map(|f| f.decode(data, p.le)).collect(),
                    hex(&data[..len.min(48)]),
                )
            } else {
                let nums = match data[1] {
                    1 | 2 => data[3..len - 2]
                        .iter()
                        .flat_map(|v| (0..8).map(move |b| Some(((v >> b) & 1) as f64)))
                        .collect(),
                    3 | 4 => data[3..len - 2]
                        .chunks_exact(2)
                        .map(|x| Some(u16::from_be_bytes([x[0], x[1]]) as f64))
                        .collect(),
                    5 | 6 | 15 | 16 => vec![Some(u16::from_be_bytes([data[4], data[5]]) as f64)],
                    _ => vec![],
                };
                (nums, views::modbus(data))
            };
            self.buf.drain(..len);
            self.accept(p, at, nums, desc)
        }
    }
}

#[derive(Clone, Default)]
struct Command {
    value: String,
    raw: bool,
    end: usize,
    crc: usize,
}
impl Command {
    fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut v = payload(&self.value, self.raw).map_err(|e| e.to_string())?;
        match self.crc {
            1 => v.push(v.iter().fold(0u8, |a, b| a.wrapping_add(*b))),
            2 => v.push(v.iter().fold(0u8, |a, b| a ^ b)),
            3 => v.extend(views::checksum(&v, 0xa001).to_le_bytes()),
            _ => {}
        }
        v.extend_from_slice([&b""[..], b"\r\n", b"\n", b"\r"][self.end]);
        if v.len() > 4096 {
            return Err("发送内容超过 4096 字节".into());
        }
        Ok(v)
    }
}
pub(super) struct Assistant {
    parser: Parser,
    page: usize,
    format: usize,
    stamp: bool,
    only_rx: bool,
    paused: Option<VecDeque<Sample>>,
    freeze: Option<u64>,
    window: usize,
    enabled: [bool; 8],
    command: Command,
    period: u64,
    repeat: Option<(Instant, Vec<u8>)>,
    history: VecDeque<Command>,
    saved: Vec<Command>,
    connection: Option<Config>,
    protocol_edit: Option<Protocol>,
    preview: bool,
}
impl Default for Assistant {
    fn default() -> Self {
        Self {
            parser: Default::default(),
            page: 0,
            format: 0,
            stamp: true,
            only_rx: false,
            paused: None,
            freeze: None,
            window: 250,
            enabled: [true; 8],
            command: Default::default(),
            period: 1000,
            repeat: None,
            history: Default::default(),
            saved: vec![],
            connection: None,
            protocol_edit: None,
            preview: false,
        }
    }
}
impl Assistant {
    pub fn halt(&mut self) {
        self.repeat = None;
        self.parser.buf.clear();
        self.parser.skip = false;
    }
    pub fn parse(&mut self, p: &Protocol, at: &Packet) {
        self.parser.push(p, at)
    }
    fn graph(&mut self, ui: &mut Ui, p: &Protocol) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.paused.is_some() {
                    "继续"
                } else {
                    "冻结"
                })
                .clicked()
            {
                self.paused = if self.paused.is_some() {
                    None
                } else {
                    Some(self.parser.rows.clone())
                }
            }
            let rows = self.paused.as_ref().unwrap_or(&self.parser.rows);
            for (i, f) in p.fields.iter().enumerate() {
                let v = rows
                    .back()
                    .and_then(|s| s.values[i])
                    .map_or("—".into(), |x| format!("{x:.3}"));
                ui.checkbox(
                    &mut self.enabled[i],
                    RichText::new(format!("{}  {} {}", f.name, v, f.unit))
                        .color(COLORS[i])
                        .strong(),
                );
            }
            ui.label("点数");
            ui.add(DragValue::new(&mut self.window).range(20..=4096).speed(5.));
        });
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size().max(vec2(135., 86.)), Sense::hover());
        fill(ui, rect, 6, c(0xf6f9fe));
        let plot = Rect::from_min_max(rect.min + vec2(74., 14.), rect.max - vec2(14., 24.));
        let rows = self.paused.as_ref().unwrap_or(&self.parser.rows);
        let start = rows.len().saturating_sub(self.window);
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for s in rows.range(start..) {
            for (i, x) in s.values.iter().enumerate() {
                if let Some(v) = x.filter(|_| self.enabled[i]) {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
        if !lo.is_finite() {
            center(ui, rect, "等待数值数据 · 请检查协议设置", 14., DIM);
            return;
        }
        let pad = ((hi - lo) * 0.09).max(hi.abs() * 1e-7).max(0.001);
        lo -= pad;
        hi += pad;
        let painter = ui.painter_at(rect);
        let hgrid = (plot.height() / 44.).clamp(2., 6.) as usize;
        for i in 0..=hgrid {
            let t = i as f32 / hgrid as f32;
            let y = plot.bottom() - t * plot.height();
            painter.hline(plot.x_range(), y, Stroke::new(1., LINE));
            let v = lo + (hi - lo) * t as f64;
            painter.text(
                pos2(plot.left() - 7., y),
                Align2::RIGHT_CENTER,
                if v.abs() > 99999. {
                    format!("{v:.1e}")
                } else {
                    format!("{v:.2}")
                },
                FontId::monospace(11.5),
                DIM,
            );
        }
        let n = (rows.len() - start).saturating_sub(1).max(1);
        let step = plot.width() / n as f32;
        let ticks = (plot.width() / 96.).clamp(2., 10.) as usize;
        for i in 0..=ticks {
            let k = i * n / ticks;
            let x = plot.left() + step * k as f32;
            painter.vline(x, plot.y_range(), Stroke::new(1., LINE));
            if let Some(s) = rows.get(start + k) {
                painter.text(
                    pos2(x, plot.bottom() + 5.),
                    if i == ticks {
                        Align2::RIGHT_TOP
                    } else {
                        Align2::LEFT_TOP
                    },
                    format!("#{}", s.seq),
                    FontId::monospace(11.),
                    DIM,
                );
            }
        }
        let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
        for i in 0..p.fields.len() {
            if !self.enabled[i] {
                continue;
            }
            let mut points = vec![];
            let flush = |pts: &mut Vec<Pos2>| {
                if pts.len() == 1 {
                    painter.circle_filled(pts[0], 2.5, COLORS[i]);
                } else if pts.len() > 1 {
                    painter.add(Shape::line(
                        std::mem::take(pts),
                        Stroke::new(1.8, COLORS[i]),
                    ));
                }
                pts.clear();
            };
            for (k, s) in rows.range(start..).enumerate() {
                if let Some(v) = s.values[i] {
                    points.push(pos2(plot.left() + step * k as f32, y(v)))
                } else {
                    flush(&mut points)
                }
            }
            flush(&mut points);
        }
        if let Some(pos) = response.hover_pos().filter(|pt| plot.contains(*pt)) {
            let k = (((pos.x - plot.left()) / step).round() as usize).min(rows.len() - start - 1);
            let s = &rows[start + k];
            let x = plot.left() + step * k as f32;
            painter.vline(x, plot.y_range(), Stroke::new(1., DIM));
            let mut tip = format!("#{}   {}", s.seq, s.at);
            for (i, v) in s.values.iter().enumerate() {
                if let Some(v) = v.filter(|_| self.enabled[i]) {
                    painter.circle_filled(pos2(x, y(v)), 3.5, COLORS[i]);
                    tip.push_str(&format!(
                        "\n{}   {v:.4} {}",
                        p.fields[i].name, p.fields[i].unit
                    ));
                }
            }
            response.on_hover_text(tip);
        }
    }
}
fn sample_row(p: &Protocol, s: &Sample) -> String {
    let mut text = format!("{:06}    {}   ", s.seq, s.at);
    for (f, v) in p.fields.iter().zip(&s.values) {
        text.push_str(&format!(
            "  {} = {} {}     ",
            f.name,
            v.map_or("—".into(), |v| format!("{v:.4}")),
            f.unit
        ))
    }
    text + &s.desc
}
fn save_samples(p: &Protocol, rows: &VecDeque<Sample>) -> anyhow::Result<()> {
    use std::io::Write;
    let Some(path) = rfd::FileDialog::new()
        .set_file_name("samples.csv")
        .save_file()
    else {
        return Ok(());
    };
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(out, "\u{feff}Index,Time")?;
    for f in &p.fields {
        write!(
            out,
            ",\"'{} {}\"",
            f.name.replace('"', "\"\""),
            f.unit.replace('"', "\"\"")
        )?
    }
    writeln!(out)?;
    for s in rows {
        write!(out, "{},{}", s.seq, s.at)?;
        for v in &s.values {
            write!(out, ",{}", v.map_or(String::new(), |x| x.to_string()))?
        }
        writeln!(out)?
    }
    out.flush()?;
    Ok(())
}
impl Pane {
    fn connected(&self) -> bool {
        self.running
            && self
                .worker
                .as_ref()
                .is_some_and(|w| w.opened.load(Ordering::Acquire))
    }
    fn send_serial(&mut self, data: Vec<u8>) {
        if !self.connected() {
            self.error = "串口未连接".into();
            self.assistant.repeat = None;
            return;
        }
        if self.worker.as_ref().unwrap().send.try_send(data).is_err() {
            self.error = "发送队列已满或连接断开".into();
            self.assistant.repeat = None
        } else {
            self.error.clear()
        }
    }
    pub(super) fn periodic(&mut self) {
        if let Some((next, data)) = &mut self.assistant.repeat {
            let now = Instant::now();
            if now >= *next {
                let period = Duration::from_millis(self.assistant.period);
                *next += period;
                if *next <= now {
                    *next = now + period
                }
                let v = data.clone();
                self.send_serial(v)
            }
        }
    }
    fn send_bar(&mut self, ui: &mut Ui) {
        let online = self.connected();
        let a = &mut self.assistant;
        let mut send = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(a.repeat.is_none(), |ui| {
                ui.selectable_value(&mut a.command.raw, false, "文本");
                ui.selectable_value(&mut a.command.raw, true, "HEX");
                choice(
                    ui,
                    "suffix",
                    &mut a.command.end,
                    &["无行尾", "CRLF", "LF", "CR"],
                    72.,
                );
                choice(
                    ui,
                    "append",
                    &mut a.command.crc,
                    &["无校验", "SUM8", "XOR8", "CRC16 Modbus"],
                    110.,
                );
                ui.menu_button("历史", |ui| {
                    if a.history.is_empty() {
                        ui.weak("暂无发送历史");
                    }
                    for cmd in &a.history {
                        if ui
                            .button(cmd.value.chars().take(45).collect::<String>())
                            .clicked()
                        {
                            a.command = cmd.clone();
                            ui.close_menu()
                        }
                    }
                });
                ui.menu_button("快捷指令", |ui| {
                    if ui
                        .add_enabled(
                            a.saved.len() < 24 && !a.command.value.is_empty(),
                            Button::new("+ 收藏当前指令"),
                        )
                        .clicked()
                    {
                        a.saved.push(a.command.clone())
                    }
                    let mut del = None;
                    for (i, cmd) in a.saved.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.button("×").clicked() {
                                del = Some(i)
                            }
                            if ui
                                .button(cmd.value.chars().take(40).collect::<String>())
                                .clicked()
                            {
                                a.command = cmd.clone();
                                ui.close_menu()
                            }
                        });
                    }
                    if let Some(i) = del {
                        a.saved.remove(i);
                    }
                });
            });
            ui.label("周期");
            ui.add_enabled(
                a.repeat.is_none(),
                DragValue::new(&mut a.period)
                    .range(50..=3600000)
                    .suffix(" ms"),
            );
            let mut periodic = a.repeat.is_some();
            if ui
                .add_enabled(online, Checkbox::new(&mut periodic, "定时发送"))
                .changed()
            {
                if periodic {
                    match a.command.bytes() {
                        Ok(data) => a.repeat = Some((Instant::now(), data)),
                        Err(e) => self.error = e,
                    }
                } else {
                    a.repeat = None
                }
            }
        });
        ui.horizontal(|ui| {
            let edit = ui.add_enabled(
                a.repeat.is_none(),
                TextEdit::singleline(&mut a.command.value)
                    .desired_width((ui.available_width() - 119.).max(80.))
                    .margin(vec2(8., 6.))
                    .hint_text(if a.command.raw {
                        "01 03 00 00 00 02"
                    } else {
                        "输入指令，按 Enter 发送"
                    }),
            );
            send |= online && edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if ui
                .add_enabled(a.repeat.is_none(), Button::new("清空"))
                .clicked()
            {
                a.command.value.clear()
            }
            send |= ui
                .add_enabled(
                    online && a.repeat.is_none(),
                    Button::new(RichText::new("  发送  ").color(WHITE)).fill(BLUE),
                )
                .clicked();
        });
        if send {
            match a.command.bytes() {
                Ok(v) => {
                    a.history
                        .retain(|c| c.value != a.command.value || c.raw != a.command.raw);
                    a.history.push_front(a.command.clone());
                    a.history.truncate(50);
                    self.send_serial(v)
                }
                Err(e) => self.error = e,
            }
        }
    }
    fn begin_protocol(&mut self) {
        let mut edit = self.d.protocol.clone();
        if edit.mode == 3 {
            edit.mode = 0
        }
        self.assistant.protocol_edit = Some(edit);
    }
    fn apply_protocol(&mut self, protocol: Protocol) {
        self.d.protocol = protocol;
        self.assistant.parser = Parser::default();
        self.assistant.paused = None;
    }
    pub(super) fn serial_dialog(&mut self, ctx: &Context) {
        if let Some(cfg) = self.assistant.connection.as_mut() {
            let (mut commit, mut cancel) = (false, false);
            let m = dialog(&format!("com-edit-{}", self.id)).show(ctx, |ui| {
                ui.set_width(750.);
                ui.heading(format!("{}  ·  串口参数", cfg.name));
                settings(ui, cfg);
                ui.weak("修改连接参数将断开串口，应用后请重新连接。协议配置保留。");
                ui.horizontal(|ui| {
                    cancel = action(ui, "取消", false);
                    ui.add_enabled_ui(cfg.baud.parse::<u32>().unwrap_or(0) > 0, |ui| {
                        commit = action(ui, "应用参数", true)
                    });
                });
            });
            if commit {
                let cfg = self.assistant.connection.take().unwrap();
                if cfg != self.d.cfg {
                    self.stop();
                    self.d.cfg = cfg;
                    self.error = "参数已更新，点击连接使其生效".into();
                }
            } else if cancel || m.should_close() {
                self.assistant.connection = None;
            }
        }
        if let Some(protocol) = self.assistant.protocol_edit.as_mut() {
            let (mut commit, mut cancel) = (false, false);
            let m=dialog(&format!("protocol-edit-{}",self.id)).show(ctx,|ui|{
          ui.set_width(750.);ui.heading(format!("{}  ·  协议设置",self.d.cfg.name));
          ui.weak("应用后从下一批接收数据开始解析，清空旧解析点。串口连接、发送任务和原始记录不受影响。");
          ui.separator();
          ScrollArea::vertical().max_height(ctx.screen_rect().height()-214.).show(ui,|ui|protocol.config(ui));
          ui.separator();
          ui.horizontal(|ui|{cancel=action(ui,"取消",false);ui.add_enabled_ui(protocol.validate().is_ok(),|ui|commit=action(ui,"应用协议",true));});
       });
            if commit {
                let protocol = self.assistant.protocol_edit.take().unwrap();
                self.apply_protocol(protocol);
            } else if cancel || m.should_close() {
                self.assistant.protocol_edit = None;
            }
        }
    }
    pub(super) fn serial_body(&mut self, ui: &mut Ui, tree: &Tree) {
        if ui.available_height() < 216. || ui.available_width() < 440. {
            ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_size(vec2(530., 300.));
                    ui.set_max_size(vec2(530., 300.));
                    self.serial_inner(ui, tree);
                });
            return;
        }
        self.serial_inner(ui, tree)
    }
    fn serial_inner(&mut self, ui: &mut Ui, tree: &Tree) {
        let online = self.connected();
        ui.horizontal_wrapped(|ui| {
            let label = if self.assistant.preview {
                "演示"
            } else if online {
                "断开"
            } else if self.running {
                "连接中"
            } else {
                "连接"
            };
            if ui
                .add_enabled(
                    !self.assistant.preview,
                    Button::new(RichText::new(label).color(if online { RED } else { TEAL }))
                        .fill(if online { c(0xffeaed) } else { GREEN }),
                )
                .clicked()
            {
                if self.running {
                    self.stop()
                } else {
                    self.error.clear();
                    self.start(tree)
                }
            }
            let c = &self.d.cfg;
            ui.label(
                RichText::new(format!(
                    "{}  ·  {}{}{}",
                    c.baud,
                    c.bits + 5,
                    ["N", "O", "E"][c.parity],
                    1 + c.stop
                ))
                .monospace()
                .color(TEXT),
            );
            if ui.button("串口参数").clicked() {
                self.assistant.connection = Some(c.clone());
            }
            if ui.button("协议设置").clicked() {
                self.begin_protocol();
            }
            ui.separator();
            ui.colored_label(TEAL, format!("RX  {} B", self.counts[0]));
            ui.colored_label(BLUE, format!("TX  {} B", self.counts[1]));
            if ui.button("清空记录").clicked() {
                self.inspect = None;
                self.reference = None;
                self.rows.clear();
                self.shown.clear();
                self.bytes = 0;
                self.total = 0;
                self.counts = [0; 2];
                self.assistant.parser = Default::default();
                self.assistant.paused = None;
                self.assistant.freeze = None;
            }
            ui.menu_button("导出", |ui| {
                if ui.button("解析数据 CSV").clicked() {
                    if let Err(e) = save_samples(&self.d.protocol, &self.assistant.parser.rows) {
                        self.error = e.to_string()
                    }
                    ui.close_menu()
                }
                for (i, f) in FORMATS.iter().enumerate() {
                    if ui.button(format!("原始记录 · {}", f.0)).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(format!("{}.{}", self.d.cfg.name, f.1))
                            .save_file()
                        {
                            if let Err(e) = save(
                                &path,
                                i,
                                self.rows.iter().filter(|p| !self.assistant.only_rx || p.rx),
                            ) {
                                self.error = e.to_string()
                            }
                        }
                        ui.close_menu()
                    }
                }
            });
        });
        if !self.error.is_empty() {
            ui.colored_label(RED, &self.error);
        }
        let a = &mut self.assistant;
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["收发数据", "实时波形", "协议解析"].iter().enumerate() {
                ui.selectable_value(&mut a.page, i, *label);
            }
            ui.separator();
            if a.page == 0 {
                choice(ui, "fmt", &mut a.format, &["UTF-8", "HEX", "ASCII"], 74.);
                ui.checkbox(&mut a.stamp, "时间");
                ui.checkbox(&mut a.only_rx, "仅 RX");
                ui.checkbox(&mut self.follow, "跟随");
                if ui
                    .button(if a.freeze.is_some() {
                        "恢复显示"
                    } else {
                        "暂停显示"
                    })
                    .clicked()
                {
                    a.freeze = if a.freeze.is_some() {
                        None
                    } else {
                        Some(self.total)
                    }
                }
            } else {
                ui.weak(format!(
                    "{}   ·   {} 帧   ·   {} 异常/跳过",
                    MODES_UI[self.d.protocol.mode], a.parser.seq, a.parser.bad
                ));
            }
        });
        ui.separator();
        let h = (ui.available_height()
            - if ui.available_width() < 728. {
                101.
            } else {
                74.
            })
        .max(80.);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_height(h);
                ui.set_max_height(h);
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                if a.page != 0 && self.d.protocol.mode == 3 {
                    ui.vertical_centered(|ui| {
                        ui.add_space((h * 0.5 - 38.).max(0.));
                        ui.label(RichText::new("当前仅收发原始数据").color(TEXT).strong());
                        if action(ui, "配置解析协议", true) {
                            let mut edit = self.d.protocol.clone();
                            edit.mode = 0;
                            a.protocol_edit = Some(edit);
                        }
                    });
                    return;
                }
                if a.page == 1 {
                    a.graph(ui, &self.d.protocol);
                    return;
                }
                let count = if a.page == 0 {
                    self.rows.len()
                } else {
                    a.parser.rows.len()
                };
                if count == 0 {
                    center(
                        ui,
                        ui.max_rect(),
                        if a.page == 2 {
                            "等待符合协议的接收数据"
                        } else if online {
                            "已连接，等待收发数据"
                        } else {
                            "暂无数据"
                        },
                        14.,
                        DIM,
                    );
                    return;
                }
                let filtered: Vec<_> = if a.page == 0 && (a.freeze.is_some() || a.only_rx) {
                    self.rows
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| {
                            (!a.only_rx || p.rx) && a.freeze.is_none_or(|id| p.id <= id)
                        })
                        .map(|(k, _)| k)
                        .collect()
                } else {
                    vec![]
                };
                let use_filter = a.page == 0 && (a.freeze.is_some() || a.only_rx);
                ui.spacing_mut().item_spacing.y = 0.;
                let width = ui.available_width();
                ScrollArea::both()
                    .id_salt(("data", a.page))
                    .auto_shrink([false, false])
                    .stick_to_bottom(self.follow)
                    .show_rows(
                        ui,
                        23.,
                        if use_filter { filtered.len() } else { count },
                        |ui, range| {
                            for i in range {
                                let (s, color) = if a.page == 2 {
                                    (sample_row(&self.d.protocol, &a.parser.rows[i]), TEXT)
                                } else {
                                    let p = &self.rows[if use_filter { filtered[i] } else { i }];
                                    let b = &p.data[..p.data.len().min(256)];
                                    let data = match a.format {
                                        0 => String::from_utf8_lossy(b)
                                            .replace('\r', "\\r")
                                            .replace('\n', "\\n"),
                                        1 => hex(b),
                                        _ => ascii(b),
                                    };
                                    (
                                        format!(
                                            "{}{}   {}{}",
                                            if a.stamp {
                                                p.time.format("%H:%M:%S%.3f   ").to_string()
                                            } else {
                                                String::new()
                                            },
                                            if p.rx { "RX" } else { "TX" },
                                            data,
                                            if b.len() < p.data.len() { " …" } else { "" }
                                        ),
                                        if p.rx { TEAL } else { BLUE },
                                    )
                                };
                                let (rect, res) = ui.allocate_exact_size(
                                    vec2(width.max(s.chars().count() as f32 * 8. + 20.), 23.),
                                    Sense::click(),
                                );
                                if a.page == 0 && !a.only_rx {
                                    let p = &self.rows[if use_filter { filtered[i] } else { i }];
                                    fill(
                                        ui,
                                        rect,
                                        0,
                                        merged_row(p.rx, i % 2 == 1, res.hovered(), false),
                                    )
                                } else if i % 2 == 0 {
                                    fill(ui, rect, 3, c(0xf4f8fd))
                                }
                                mono(ui, rect.left() + 5., rect.center().y, s, 13., color);
                                if res.double_clicked() && a.page == 0 {
                                    let p = &self.rows[if use_filter { filtered[i] } else { i }];
                                    self.inspect = Some(p.clone())
                                }
                            }
                        },
                    );
            },
        );
        ui.separator();
        self.send_bar(ui);
    }
}
pub(super) fn preview(app: &mut Studio, options: bool) {
    app.next += 1;
    app.layout.zoom = None;
    let mut d = Draft::new(Node {
        id: DEMO.into(),
        name: "串口调试助手预览".into(),
        port: "模拟数据".into(),
        ..Default::default()
    });
    d.cfg.mode = 0;
    d.protocol = Protocol::default();
    d.sync();
    for (i, f) in d.protocol.fields.iter_mut().enumerate() {
        f.name = ["温度", "湿度", "电压"][i].into();
        f.unit = ["°C", "%", "V"][i].into()
    }
    let mut p = Pane::new(app.next, d);
    p.assistant.page = 1;
    p.assistant.preview = true;
    for k in 0..220 {
        let t = k as f64 * 0.103;
        p.push(
            Packet::new(
                "Demo",
                true,
                format!(
                    "{:.2},{:.2},{:.2}\r\n",
                    24. + 5. * t.sin() + 1.5 * (t * 2.5).cos(),
                    45. + 6. * (t * 0.56).cos() + 1.3 * (t * 3.).sin(),
                    12. + 0.9 * t.cos()
                )
                .into_bytes(),
            ),
            "",
        )
    }
    if options {
        p.begin_protocol();
    }
    app.panes.push(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_then_protocol() {
        let mut d = Draft::new(demo_source());
        d.cfg.mode = 0;
        d.sync();
        assert_eq!(d.protocol.mode, 3);
        let mut pane = Pane::new(1, d);
        let (tx, _rx) = mpsc::sync_channel(1);
        pane.worker = Some(Session {
            input: mpsc::channel().1,
            send: tx,
            opened: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        });
        pane.running = true;
        pane.assistant.repeat = Some((Instant::now(), vec![42]));
        pane.push(Packet::new("test", true, b"1,2,3\n".to_vec()), "");
        assert!(pane.assistant.parser.rows.is_empty());
        pane.begin_protocol();
        assert_eq!(pane.d.protocol.mode, 3);
        let protocol = pane.assistant.protocol_edit.take().unwrap();
        pane.apply_protocol(protocol);
        pane.push(Packet::new("test", true, b"4,5,6\n".to_vec()), "");
        assert!(pane.connected() && pane.assistant.repeat.is_some());
        assert_eq!(pane.rows.len(), 2);
        assert_eq!(pane.assistant.parser.rows[0].values[0], Some(4.));
    }
    fn protocol(s: &str) -> Protocol {
        let p: Protocol = serde_json::from_str(s).unwrap();
        p.validate().unwrap();
        p
    }
    fn feed(parser: &mut Parser, p: &Protocol, b: &[u8]) {
        parser.push(p, &Packet::new("test", true, b.to_vec()))
    }
    #[test]
    fn text_frames() {
        let p = protocol(include_str!("../../examples/Telemetry.json"));
        let mut v = Parser::default();
        feed(&mut v, &p, b"T=23.");
        assert!(v.rows.is_empty());
        feed(&mut v, &p, b"5,H=45.6,U=12\r\n1,2,3\nbad\n");
        assert_eq!(v.rows[0].values, vec![Some(23.5), Some(45.6), Some(12.)]);
        assert_eq!(v.rows.len(), 2);
        assert_eq!(v.bad, 1);
    }
    #[test]
    fn binary_split_corrupt() {
        let mut p = protocol(include_str!("../../examples/Binary.json"));
        let mut v = Parser::default();
        let mut data = vec![0xaa, 0x55, 0xeb, 0, 0xc8, 1, 0xe0, 0x2e];
        data.push(data.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        let mut invalid = data.clone();
        invalid[8] ^= 2;
        feed(&mut v, &p, &invalid);
        feed(&mut v, &p, &data[..1]);
        feed(&mut v, &p, &data[1..]);
        assert_eq!(v.rows.len(), 1);
        assert_eq!(v.rows[0].values, vec![Some(23.5), Some(45.6), Some(12.)]);
        let f = &mut p.fields[0];
        f.index = 0;
        assert_eq!(f.decode(&[0xff, 0xfe], false), Some(-2.));
        f.kind = 6;
        assert_eq!(f.decode(&1.25f32.to_le_bytes(), true), Some(1.25));
        p.fields[1].index = 7;
        assert!(p.validate().is_err());
    }
    #[test]
    fn modbus_responses() {
        let p = protocol(include_str!("../../examples/Modbus.json"));
        let mut v = Parser::default();
        let mut b = vec![1, 3, 6, 0, 235, 1, 200, 0x2e, 0xe0];
        b.extend(views::checksum(&b, 0xa001).to_le_bytes());
        feed(&mut v, &p, &[1, 3, 250]);
        feed(&mut v, &p, &b[..2]);
        feed(&mut v, &p, &b[2..]);
        feed(&mut v, &p, &b);
        assert_eq!(v.rows.len(), 2);
        assert_eq!(v.rows[0].values, vec![Some(23.5), Some(45.6), Some(12.)]);
    }
    #[test]
    fn transmit_and_stop() {
        let mut cmd = Command {
            value: "01 03 00 00 00 0A".into(),
            raw: true,
            crc: 3,
            end: 0,
        };
        assert_eq!(hex(&cmd.bytes().unwrap()), "01 03 00 00 00 0A C5 CD");
        cmd = Command {
            value: "AT".into(),
            end: 1,
            ..Default::default()
        };
        assert_eq!(cmd.bytes().unwrap(), b"AT\r\n");
        let mut p = Pane::new(1, Draft::new(demo_source()));
        let (tx, commands) = mpsc::sync_channel(1);
        p.running = true;
        p.worker = Some(Session {
            input: mpsc::channel().1,
            send: tx,
            opened: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        });
        p.assistant.repeat = Some((Instant::now(), vec![42]));
        p.periodic();
        p.periodic();
        assert_eq!(commands.try_recv().unwrap(), vec![42]);
        assert!(commands.try_recv().is_err());
        p.stop();
        assert!(p.assistant.repeat.is_none());
    }
}
