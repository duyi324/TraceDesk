use super::*;

pub(super) const VISUALS: usize = 13;
pub(super) const VIEWS: [&str; 16] = [
    "原始数据 · Raw Data",
    "数据 · Data",
    "报文 · Packet",
    "统计 · Statistics",
    "结构 · Structure",
    "请求 · Request",
    "控制台 · Console",
    "PPP",
    "请求配对 · New Request",
    "行 · Line",
    "自定义 · Custom",
    "MODBUS RTU",
    "协议解码 · Decoder",
    "录制 · JSONL",
    "文本导出 · TXT",
    "原始导出 · BIN",
];
const DESC: [&str; 16] = [
    "收发时间、十六进制和 ASCII 对照，双击看完整数据。",
    "按 UTF-8 读取每条数据，转义换行。",
    "按采集记录显示来源、长度与前 12 字节。",
    "统计会话总量、收发比例及保留条数。",
    "显示记录字段、采集长度及首字节的数值解释。",
    "按收发记录展示读写方向、序号和时间间隔，非驱动 IRP。",
    "分方向拼接终端文本，处理回车、退格和换行。",
    "异步 PPP 定界、转义还原、协议号及 FCS16 校验。",
    "按 TX 后首个 RX 估算请求响应延迟，不代表协议事务。",
    "按方向跨记录拼接，以 LF 分行，保留未结束行。",
    "用 {id} {time} {dir} {source} {len} {hex} {text} 排版。",
    "每条记录按一个 RTU 帧解析地址、功能码、数据及 CRC。",
    "Modbus TCP、CAN、Protobuf 和 C 结构体，可双击定位每个字段的原始字节。",
    "将通过采集筛选的报文持续保存为可重新打开的 JSONL。",
    "持续写入时间、方向、HEX 与 ASCII。",
    "按采集顺序直接追加原始字节，不含时间和分隔符。",
];

impl Draft {
    pub(super) fn processing(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("处理模块").strong().color(TEXT));
            ui.weak("单击添加或移除，首个视图默认打开");
            if ui.small_button("全部视图").clicked() {
                for i in 0..VISUALS {
                    if !self.modules.contains(&i) {
                        self.modules.push(i)
                    }
                }
            }
            if ui.small_button("重置").clicked() {
                self.modules = vec![0, 1, 2, 3]
            }
        });
        let mut hover = None;
        ui.columns(2, |cols| {
            for (index, col) in cols.iter_mut().enumerate() {
                let picked = index == 1;
                let list: Vec<_> = if picked {
                    self.modules.clone()
                } else {
                    (0..VIEWS.len())
                        .filter(|i| !self.modules.contains(i))
                        .collect()
                };
                Frame::new()
                    .inner_margin(8)
                    .fill(if picked { c(0xf1f6ff) } else { BG })
                    .corner_radius(8)
                    .show(col, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(if picked {
                                format!("已选处理   {}", list.len())
                            } else {
                                format!("可用处理   {}", list.len())
                            })
                            .color(if picked { BLUE } else { DIM })
                            .strong(),
                        );
                        ScrollArea::vertical()
                            .id_salt(("pick", index))
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .max_height((ui.ctx().screen_rect().height() - 456.).clamp(190., 355.))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.;
                                for (k, i) in list.into_iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let label = format!(
                                            "{}   {}",
                                            if picked { "−" } else { "+" },
                                            VIEWS[i]
                                        );
                                        let res = ui.add_sized(
                                            [
                                                ui.available_width()
                                                    - if picked { 35. } else { 10. },
                                                25.,
                                            ],
                                            Button::new(
                                                RichText::new(label).color(if i >= VISUALS {
                                                    TEAL
                                                } else {
                                                    TEXT
                                                }),
                                            )
                                            .fill(WHITE)
                                            .stroke(Stroke::NONE),
                                        );
                                        if res.hovered() {
                                            hover = Some(i)
                                        }
                                        if res.clicked() {
                                            if picked {
                                                self.modules.retain(|j| *j != i)
                                            } else {
                                                self.modules.push(i)
                                            }
                                        }
                                        if picked
                                            && k > 0
                                            && ui.small_button("↑").on_hover_text("上移").clicked()
                                        {
                                            self.modules.swap(k, k - 1)
                                        }
                                    });
                                }
                            });
                    });
            }
        });
        ui.add(
            Label::new(
                RichText::new(
                    hover
                        .map(|i| DESC[i])
                        .unwrap_or("导出模块会在开始后持续写入新文件。视图共享同一份数据。"),
                )
                .color(DIM)
                .size(13.),
            )
            .truncate(),
        );
        if self.modules.contains(&10) {
            ui.horizontal(|ui| {
                ui.label("模板");
                ui.add(TextEdit::singleline(&mut self.template).desired_width(560.));
            });
        }
        if self.modules.iter().any(|i| *i >= VISUALS) {
            ui.horizontal(|ui| {
                if ui.button("输出文件夹").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_folder()
                {
                    self.folder = Some(path)
                }
                ui.menu_button("分卷与磁盘…", |ui| policy_ui(ui, &mut self.policy));
                ui.add(
                    Label::new(
                        self.folder
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "请选择保存位置".into()),
                    )
                    .truncate(),
                );
            });
        }
        ui.horizontal(|ui| {
            ui.label("采集筛选");
            for (i, v) in ["全部", "RX", "TX"].iter().enumerate() {
                ui.selectable_value(&mut self.capture_dir, i, *v);
            }
            ui.add(
                TextEdit::singleline(&mut self.capture_q)
                    .hint_text("HEX / ASCII / 来源，留空采集全部")
                    .desired_width(325.),
            );
        });
        self.view = self
            .modules
            .iter()
            .copied()
            .find(|v| *v < VISUALS)
            .unwrap_or(0);
    }
    pub(super) fn ready(&self) -> bool {
        self.cfg.mode == 5
            || (self.modules.iter().any(|v| *v < VISUALS)
                && (!self.modules.iter().any(|v| *v >= VISUALS) || self.folder.is_some()))
    }
}
pub(super) use crate::recording::Recorder;
fn policy_ui(ui: &mut Ui, p: &mut crate::recording::Policy) {
    ui.set_min_width(325.);

    ui.strong("任一条件达到时，切换到新分卷");
    Grid::new("record-limits")
        .num_columns(2)
        .spacing(vec2(18., 6.))
        .show(ui, |ui| {
            ui.label("每卷容量");
            ui.add(
                DragValue::new(&mut p.part_mib)
                    .range(1..=16384)
                    .suffix(" MiB"),
            );
            ui.end_row();
            ui.label("分卷时长");
            ui.add(
                DragValue::new(&mut p.part_minutes)
                    .range(0..=10080)
                    .suffix(" 分钟"),
            );
            ui.end_row();
            ui.label("分卷条数");
            ui.add(
                DragValue::new(&mut p.part_rows)
                    .range(0..=100000000)
                    .speed(100.),
            );
            ui.end_row();
            ui.label("本次录制容量上限");
            ui.add(
                DragValue::new(&mut p.budget_mib)
                    .range(0..=16777216)
                    .suffix(" MiB"),
            );
            ui.end_row();
            ui.label("磁盘至少预留");
            ui.add(
                DragValue::new(&mut p.reserve_mib)
                    .range(0..=16777216)
                    .suffix(" MiB"),
            );
            ui.end_row();
            ui.label("刷新写入缓冲");
            ui.add(
                DragValue::new(&mut p.flush_ms)
                    .range(100..=60000)
                    .suffix(" ms"),
            );
            ui.end_row();
        });
    ui.checkbox(&mut p.durable, "每次刷新同步到磁盘（较慢）");
    ui.weak("0 关闭该限制。各格式合计，不含索引文件。");
    ui.weak("达到容量上限或预留空间时停止，不删除历史。");
    if ui.button("恢复默认").clicked() {
        *p = Default::default();
    }
}
impl Recorder {
    pub(super) fn create(d: &Draft, id: u64) -> anyhow::Result<Option<Self>> {
        if d.cfg.mode == 5 || !d.modules.iter().any(|i| *i >= VISUALS) {
            return Ok(None);
        }
        let dir = d
            .folder
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("需要输出目录"))?;
        let enabled = std::array::from_fn(|i| d.modules.contains(&(VISUALS + i)));
        Self::start(dir, id, enabled, d.policy.clone()).map(Some)
    }
}
fn dir(p: &Packet) -> &'static str {
    if p.rx { "RX" } else { "TX" }
}
impl Pane {
    fn start_writing(&mut self) -> anyhow::Result<()> {
        let path = self
            .d
            .folder
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("请选择录制目录"))?;
        let recorder = Recorder::start(path, self.id, self.formats, self.d.policy.clone())?;
        if let Some(w) = &self.worker {
            w.change_recording(Some(recorder.input()))?;
        } else if !self.lab.offline {
            anyhow::bail!("采集源尚未启动")
        }
        self.record_stats = Some(recorder.stats.clone());
        self.recorder = Some(recorder);
        self.error.clear();
        Ok(())
    }
    pub(super) fn finish_writing(&mut self) {
        if let Some(mut rec) = self.recorder.take() {
            if let Some(w) = &self.worker {
                let _ = w.change_recording(None);
            }
            if let Err(e) = rec.finish() {
                self.error = format!("录制结束    {e:#}")
            }
        }
    }
    pub(super) fn recording_menu(&mut self, ui: &mut Ui) {
        if self.record.is_some()
            || self.d.cfg.mode == 5
            || (!self.running && self.record_stats.is_none())
        {
            return;
        }
        let recording = self.recorder.is_some();
        let [saved, bytes, part, missed, failed] =
            self.record_stats.as_ref().map_or([0; 5], |s| s.snapshot());
        let label = if recording {
            format!("● 录制 {saved}")
        } else if saved > 0 {
            format!("已录制 {saved}")
        } else {
            "录制".into()
        };
        ui.menu_button(
            RichText::new(label).color(if recording { RED } else { TEXT }),
            |ui| {
                ui.set_min_width(338.);
                if self.record_stats.is_some() {
                    ui.strong(format!(
                        "第 {part} 卷    {saved} 条    {:.2} MiB",
                        bytes as f64 / 1048576.
                    ));
                    if missed != 0 {
                        ui.colored_label(RED, format!("未录制 {missed} 条"));
                    }
                    if failed != 0 {
                        ui.colored_label(RED, format!("{failed} 卷需要重新建立索引"));
                    }
                }
                if let Some(path) = &self.d.folder {
                    ui.add(Label::new(path.display().to_string()).wrap());
                }
                if recording {
                    if ui.button("结束录制，继续监控").clicked() {
                        self.finish_writing();
                        self.d.modules.retain(|i| *i < VISUALS);
                        ui.close_menu();
                    }
                } else if self.running {
                    ui.horizontal(|ui| {
                        for (i, label) in ["JSONL", "TXT", "BIN"].iter().enumerate() {
                            ui.checkbox(&mut self.formats[i], *label);
                        }
                    });
                    policy_ui(ui, &mut self.d.policy);
                    ui.separator();
                    if ui
                        .add_enabled(
                            self.formats.contains(&true),
                            Button::new(RichText::new("选择目录并开始录制…").color(BLUE)),
                        )
                        .clicked()
                    {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            self.d.folder = Some(folder);
                            if let Err(e) = self.start_writing() {
                                self.error = format!("{e:#}")
                            }
                        }
                        ui.close_menu();
                    }
                }
            },
        );
        if missed > 0 {
            ui.colored_label(RED, format!("录制遗漏 {missed}"));
        }
        if failed > 0 {
            ui.colored_label(RED, "需重建索引");
        }
    }
}
pub(super) use crate::capture::checksum;
pub(super) fn modbus(d: &[u8]) -> String {
    if !(4..=256).contains(&d.len()) {
        return format!("RTU 长度无效 · {} B", d.len());
    }
    let code = d[1];
    let payload = &d[2..d.len() - 2];
    let func = match code & 0x7f {
        1 => "读线圈",
        2 => "读离散输入",
        3 => "读保持寄存器",
        4 => "读输入寄存器",
        5 => "写线圈",
        6 => "写寄存器",
        15 => "写多个线圈",
        16 => "写多个寄存器",
        _ => "其他",
    };
    let detail = if code >= 128 {
        format!(
            "异常码 {}",
            payload.first().map_or("?".to_string(), |v| v.to_string())
        )
    } else if payload.len() == 4 && matches!(code, 1..=6 | 15 | 16) {
        format!(
            "起址 {}  数量/值 {}",
            u16::from_be_bytes([payload[0], payload[1]]),
            u16::from_be_bytes([payload[2], payload[3]])
        )
    } else {
        hex(payload)
    };
    format!(
        "CRC {}  站 {}  {:02X} {}  {}",
        if checksum(d, 0xa001) == 0 {
            "OK"
        } else {
            "错误"
        },
        d[0],
        code,
        func,
        detail
    )
}
pub(super) fn render(view: usize, p: &Packet, prev: Option<&Packet>, template: &str) -> String {
    let data = &p.data[..p.data.len().min(128)];
    let mut body = match view {
        1 => String::from_utf8_lossy(data)
            .replace('\r', "\\r")
            .replace('\n', "\\n"),
        2 => format!(
            "{}   {} B   {}",
            p.source,
            p.len,
            hex(&data[..data.len().min(12)])
        ),
        4 => format!(
            "#{}   {}  原长 {}  实收 {}  u8 {:?}  u16 LE {:?}  BE {:?}",
            p.id,
            p.source,
            p.len,
            p.data.len(),
            data.first(),
            data.get(..2).map(|d| u16::from_le_bytes([d[0], d[1]])),
            data.get(..2).map(|d| u16::from_be_bytes([d[0], d[1]]))
        )
        .replace("Some(", "")
        .replace(')', "")
        .replace("None", "—"),
        5 => format!(
            "#{}  {}  {} B  Δ {} µs  {}",
            p.id,
            if p.rx { "READ" } else { "WRITE" },
            p.len,
            prev.and_then(|v| (p.time - v.time).num_microseconds())
                .unwrap_or_default(),
            hex(&data[..data.len().min(12)])
        ),
        10 => template
            .replace("{id}", &p.id.to_string())
            .replace("{time}", &p.time.format("%H:%M:%S%.3f").to_string())
            .replace("{dir}", dir(p))
            .replace("{len}", &p.len.to_string())
            .replace("{source}", &p.source)
            .replace("{hex}", &hex(data))
            .replace("{text}", &ascii(data)),
        11 => modbus(&p.data),
        _ => format!("{:<47}   │  {}", hex(data), ascii(data)),
    };
    if data.len() < p.data.len() && !matches!(view, 2 | 4 | 5 | 11) {
        body.push_str(&format!(" …  共 {} B · 双击展开", p.data.len()));
    }
    body
}
fn ppp(data: &[u8]) -> String {
    if data.len() < 3 {
        return "PPP 帧过短".into();
    }
    let crc = checksum(data, 0x8408) == 0xf0b8;
    let info = &data[..data.len() - 2];
    let info = info.strip_prefix(&[255, 3]).unwrap_or(info);
    let (proto, offset) = match info {
        [a, ..] if a & 1 == 1 => (*a as u16, 1),
        [a, b, ..] => (u16::from_be_bytes([*a, *b]), 2),
        _ => return "PPP 协议号缺失".into(),
    };
    let name = match proto {
        0x21 => "IPv4",
        0x57 => "IPv6",
        0xc021 => "LCP",
        0x8021 => "IPCP",
        0xc023 => "PAP",
        0xc223 => "CHAP",
        _ => "其他",
    };
    format!(
        "FCS {}  {proto:04X} {name}  {} B  {}",
        if crc { "OK" } else { "错误" },
        info.len() - offset,
        hex(&info[offset..info.len().min(offset + 64)])
    )
}
#[derive(Default)]
pub(super) struct StreamView {
    view: usize,
    last: u64,
    lines: VecDeque<(u64, bool, String)>,
    buf: [Vec<u8>; 2],
    escape: [bool; 2],
    started: [bool; 2],
    pending: Option<(u64, chrono::DateTime<chrono::Local>)>,
}
impl StreamView {
    fn line(&mut self, p: &Packet, s: String) {
        self.lines.push_back((p.id, p.rx, s));
        if self.lines.len() > 4096 {
            self.lines.pop_front();
        }
    }
    fn feed(&mut self, p: &Packet) {
        self.last = p.id;
        let i = (!p.rx) as usize;
        if self.view == 8 {
            if !p.rx {
                if let Some((id, _)) = self.pending.take() {
                    self.line(p, format!("TX #{id}  未配对"))
                }
                self.pending = Some((p.id, p.time));
            } else if let Some((id, time)) = self.pending.take() {
                self.line(
                    p,
                    format!(
                        "TX #{id}  →  RX #{}   {:.3} ms   {} B",
                        p.id,
                        (p.time - time).num_microseconds().unwrap_or_default() as f64 / 1000.,
                        p.len
                    ),
                )
            } else {
                self.line(p, format!("RX #{}  无前置请求", p.id))
            }
            return;
        }
        for &b in &p.data {
            if self.view == 7 {
                if b == 0x7e {
                    if self.started[i] && !self.buf[i].is_empty() {
                        self.line(p, ppp(&self.buf[i]));
                    }
                    self.buf[i].clear();
                    self.started[i] = true;
                    self.escape[i] = false;
                } else if self.started[i] {
                    if self.escape[i] {
                        self.buf[i].push(b ^ 32);
                        self.escape[i] = false
                    } else if b == 0x7d {
                        self.escape[i] = true
                    } else {
                        self.buf[i].push(b)
                    }
                    if self.buf[i].len() > 65536 {
                        self.buf[i].clear();
                        self.started[i] = false;
                        self.line(p, "PPP 帧过长".into())
                    }
                }
            } else if b == 10 || self.buf[i].len() >= 2048 {
                let line = String::from_utf8_lossy(&self.buf[i])
                    .trim_end_matches('\r')
                    .to_string();
                self.line(p, line);
                self.buf[i].clear();
                if b != 10 {
                    self.buf[i].push(b)
                }
            } else if self.view == 6 && b == 8 {
                self.buf[i].pop();
            } else {
                if self.view == 6 && self.buf[i].last() == Some(&13) {
                    self.buf[i].clear()
                }
                self.buf[i].push(b)
            }
        }
    }
}
impl Pane {
    pub(super) fn stream_view(&mut self, ui: &mut Ui, reset: bool, base: u64) {
        let v = self.d.view;
        let s = &mut self.stream;
        if reset || s.view != v || s.last < base.saturating_sub(1) {
            *s = StreamView {
                view: v,
                ..Default::default()
            }
        }
        let (rows, shown) = if self.d.rule.mode == 0 {
            (&self.rows, &self.shown)
        } else {
            (&self.frames.rows, &self.frames.shown)
        };
        let from = shown.partition_point(|id| *id <= s.last);
        let to = (from + 256).min(shown.len());
        for k in from..to {
            s.feed(&rows[(shown[k] - base) as usize])
        }
        if to < shown.len() {
            ui.ctx().request_repaint()
        }
        while s.lines.front().is_some_and(|l| l.0 < base) {
            s.lines.pop_front();
        }
        ui.weak(DESC[v]);
        if let Some((id, _)) = s.pending {
            ui.label(format!("TX #{id}  等待响应"));
        }
        if v == 6 || v == 9 {
            for (i, b) in s.buf.iter().enumerate() {
                if !b.is_empty() {
                    ui.add(
                        Label::new(format!(
                            "{} … {}",
                            ["RX", "TX"][i],
                            String::from_utf8_lossy(b)
                        ))
                        .truncate(),
                    );
                }
            }
        }
        ScrollArea::both()
            .id_salt(v)
            .auto_shrink([false, false])
            .stick_to_bottom(self.follow)
            .show_rows(ui, 20., s.lines.len(), |ui, range| {
                for i in range {
                    let (id, rx, text) = &s.lines[i];
                    let label = if v == 6 {
                        text.clone()
                    } else {
                        format!("#{id}  {}  {text}", if *rx { "RX" } else { "TX" })
                    };
                    ui.add(
                        Label::new(RichText::new(label).monospace().color(if *rx {
                            TEAL
                        } else {
                            BLUE
                        }))
                        .extend(),
                    );
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn packet(id: u64, rx: bool, bytes: &[u8]) -> Packet {
        let mut p = Packet::new("test", rx, bytes.to_vec());
        p.id = id;
        p
    }
    #[test]
    fn rtu_and_ppp() {
        let mut request = vec![1, 3, 0, 0, 0, 10, 0xc5, 0xcd];
        assert!(modbus(&request).contains("CRC OK"));
        request[2] ^= 1;
        assert!(modbus(&request).contains("CRC 错误"));
        let mut d = vec![0xff, 3, 0, 0x21, 0x7e];
        d.extend((!checksum(&d, 0x8408)).to_le_bytes());
        let mut stream = StreamView {
            view: 7,
            ..Default::default()
        };
        stream.feed(&packet(1, true, &[0x7e, 0xff, 3, 0, 0x21, 0x7d]));
        let mut tail = vec![0x5e];
        for &b in &d[5..] {
            if b == 0x7d || b == 0x7e {
                tail.extend([0x7d, b ^ 32])
            } else {
                tail.push(b)
            }
        }
        tail.push(0x7e);
        stream.feed(&packet(2, true, &tail));
        assert!(stream.lines[0].2.contains("FCS OK  0021 IPv4"));
    }
    #[test]
    fn split_lines_and_pair() {
        let mut stream = StreamView {
            view: 9,
            ..Default::default()
        };
        let a = packet(1, false, b"ab");
        let b = packet(2, true, b"xy\n");
        let c = packet(3, false, b"cd\r\n");
        for p in [&a, &b, &c] {
            stream.feed(p)
        }
        assert_eq!(stream.lines[0].2, "xy");
        assert_eq!(stream.lines[1].2, "abcd");
        let mut pair = StreamView {
            view: 8,
            ..Default::default()
        };
        pair.feed(&a);
        pair.feed(&b);
        assert!(pair.lines[0].2.contains("RX #2"));
        assert_eq!(render(10, &a, None, "{dir} {text}"), "TX ab");
    }
    #[test]
    fn recording() {
        let path = std::env::temp_dir().join(format!(
            "td-test-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_micros()
        ));
        std::fs::create_dir(&path).unwrap();
        let mut d = Draft::new(demo_source());
        d.folder = Some(path.clone());
        d.modules = vec![0, 13, 14, 15];
        let mut w = Recorder::create(&d, 1).unwrap().unwrap();
        assert!(w.input().send(&packet(1, false, b"hello")));
        w.finish().unwrap();
        let files = std::fs::read_dir(&path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 4);
        for f in files {
            match f.extension().unwrap().to_str().unwrap() {
                "jsonl" => assert_eq!(load(&f).unwrap()[0].data, b"hello"),
                "bin" => assert_eq!(std::fs::read(&f).unwrap(), b"hello"),
                "tdx" => assert!(f.metadata().unwrap().len() > 16),
                _ => assert!(std::fs::read_to_string(&f).unwrap().contains("TX")),
            }
            std::fs::remove_file(f).unwrap();
        }
        std::fs::remove_dir(path).unwrap();
    }
}
