use crate::{capture::*, style::*};
use eframe::egui::*;
use std::path::PathBuf;
#[derive(Default)]
pub struct Dialogs {
    pub prefs: bool,
    pub draft: LayoutSpec,
    pub layout: LayoutSpec,
    pub notice: String,
    split: bool,
    pair_open: bool,
    pair_error: String,
    a: String,
    b: String,
    status: crate::pairs::Status,
    confirm_remove: Option<crate::pairs::Pair>,
    preview: Option<PathBuf>,
    frame: u32,
}
impl Dialogs {
    pub fn new(ctx: &Context, preview: Option<PathBuf>) -> Self {
        let layout = if cfg!(test) || preview.is_some() {
            LayoutSpec::default()
        } else {
            LayoutSpec::load()
        };
        setup(ctx, layout.font);
        Self {
            draft: layout.clone(),
            layout,
            preview,
            a: "11".into(),
            b: "12".into(),
            ..Default::default()
        }
    }
    #[cfg(test)]
    pub fn pair_visible(&self) -> bool {
        self.pair_open
    }
    pub fn preview_pairs(&mut self) {
        if self.preview.is_none() {
            return;
        }
        self.status = crate::pairs::Status {
            installed: true,
            ready: true,
            auto: true,
            list: vec![
                crate::pairs::Pair {
                    slot: 0,
                    a: 11,
                    b: 12,
                    online: true,
                },
                crate::pairs::Pair {
                    slot: 1,
                    a: 13,
                    b: 14,
                    online: true,
                },
            ],
        };
        self.a = "15".into();
        self.b = "16".into();
        self.pair_open = true;
    }
    pub fn open_pair(&mut self) {
        self.status = crate::pairs::status();
        self.confirm_remove = None;
        self.pair_error.clear();
        self.pair_open = true;
    }
    pub fn pair_dialog(&mut self, ctx: &Context) -> bool {
        if !self.pair_open {
            return false;
        }
        let mut changed = false;
        let reply = dialog("pair-management").show(ctx, |ui| {
            heading(
                ui,
                "虚拟串口管理",
                "TracePair  ·  每对独立收发，两端均支持监控",
                10,
            );
            ui.set_width(540.);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("已保存  {} / 16 对", self.status.list.len()))
                        .strong()
                        .color(TEXT),
                );
                if self.status.auto {
                    ui.colored_label(TEAL, "开机自动恢复");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("刷新").clicked() {
                        self.open_pair();
                        changed = true
                    }
                });
            });
            if self.preview.is_some() {
                ui.weak("模拟数据预览 · 不执行设备操作");
            }
            let ready = self.status.ready && elevated() && self.preview.is_none();
            let mut command = None;
            ScrollArea::vertical().max_height(214.).show(ui, |ui| {
                if self.status.list.is_empty() {
                    ui.weak("还没有已保存的串口对。选择两个未占用的端口号即可创建。");
                }
                for p in &self.status.list {
                    ui.push_id(p.slot, |ui| {
                        Frame::new()
                            .fill(BG)
                            .inner_margin(8)
                            .corner_radius(7)
                            .show(ui, |ui| {
                                ui.set_width(522.);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("COM{}  ↔  COM{}", p.a, p.b))
                                            .size(15.)
                                            .strong()
                                            .color(TEXT),
                                    );
                                    ui.colored_label(
                                        if p.online { TEAL } else { c(0xae5c12) },
                                        if p.online { "在线" } else { "未恢复" },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if self.confirm_remove.as_ref() == Some(p) {
                                            if ui.button("取消").clicked() {
                                                self.confirm_remove = None
                                            }
                                            if ui
                                                .add_enabled(
                                                    ready,
                                                    Button::new(
                                                        RichText::new("确认移除")
                                                            .color(c(0xb02c32)),
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                command = Some((2, p.clone()))
                                            }
                                        } else {
                                            if ui.add_enabled(ready, Button::new("移除")).clicked()
                                            {
                                                self.confirm_remove = Some(p.clone())
                                            }
                                            if !p.online
                                                && ui
                                                    .add_enabled(ready, Button::new("重试"))
                                                    .clicked()
                                            {
                                                command = Some((3, p.clone()))
                                            }
                                        }
                                    });
                                });
                            });
                    });
                }
            });
            ui.separator();
            ui.label(RichText::new("新建串口对").strong().color(TEXT));
            ui.horizontal(|ui| {
                ui.label("COM");
                ui.add(
                    TextEdit::singleline(&mut self.a)
                        .char_limit(3)
                        .desired_width(91.),
                );
                ui.colored_label(BLUE, "↔");
                ui.label("COM");
                ui.add(
                    TextEdit::singleline(&mut self.b)
                        .char_limit(3)
                        .desired_width(91.),
                );
                if ui
                    .add_enabled_ui(ready && self.status.list.len() < 16, |ui| {
                        action(ui, "创建串口对", true)
                    })
                    .inner
                {
                    let result = crate::pairs::create(&self.a, &self.b);
                    if result.is_ok() {
                        let used = devices(0);
                        let mut free = (11..=999)
                            .chain(1..11)
                            .filter(|k| !used.contains(&format!("COM{k}")));
                        self.a = free.next().unwrap_or(11).to_string();
                        self.b = free.next().unwrap_or(12).to_string();
                    }
                    self.open_pair();
                    changed = true;
                    if let Err(err) = result {
                        self.pair_error = format!("{err:#}")
                    }
                }
            });
            if let Some((op, p)) = command {
                let result = crate::pairs::manage(op, &p);
                self.open_pair();
                changed = true;
                if let Err(err) = result {
                    self.pair_error = format!("{err:#}")
                }
            }
            if !self.pair_error.is_empty() {
                ui.colored_label(c(0xb02c32), &self.pair_error);
            }
            ui.weak(if !self.status.installed {
                "请先安装 TracePair 驱动。"
            } else if !self.status.ready {
                "未检测到多对管理接口。请升级 TracePair 驱动并重启系统。"
            } else if !elevated() {
                "请以管理员身份运行。"
            } else if !self.status.auto {
                "当前驱动未设为自动启动，请升级 TracePair。"
            } else {
                "端口号 1–999。移除前请断开本对的直连和监控，其他串口对不受影响。"
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, "关闭", false) {
                    self.pair_open = false
                }
            });
        });
        if reply.should_close() {
            self.pair_open = false
        }
        changed
    }
    pub fn screenshot(&mut self, ctx: &Context) {
        if let Some(path) = &self.preview {
            self.frame += 1;
            if self.frame == 5 {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
            }
            let done = ctx.input(|i| {
                for e in &i.events {
                    if let Event::Screenshot { image, .. } = e {
                        let bytes: Vec<u8> =
                            image.pixels.iter().flat_map(|p| p.to_array()).collect();
                        let _ = image::save_buffer(
                            path,
                            &bytes,
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        );
                        return true;
                    }
                }
                false
            });
            if done || self.frame > 100 {
                ctx.send_viewport_cmd(ViewportCommand::Close)
            }
            ctx.request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_rows_track_eviction_and_column_changes() {
        let mut rows = std::collections::VecDeque::new();
        let mut ids = std::collections::VecDeque::new();
        let mut index = LineIndex::default();
        for id in 1..2000 {
            let mut p = Packet::new("trace", id % 2 == 0, vec![0; 17]);
            p.id = id;
            rows.push_back(p);
            ids.push_back(id);
            if rows.len() > 101 {
                rows.pop_front();
                ids.pop_front();
            }
            index.update(&rows, &ids, ids[0], 1, 8);
            let count = ids.iter().filter(|n| *n % 2 == 0).count();
            assert_eq!(index.ranges.len(), count);
            if count > 0 {
                assert_eq!(index.end - index.ranges[0].0, count * 3)
            }
        }
        index.update(&rows, &ids, ids[0], 1, 32);
        assert_eq!(index.end, 50);
        index.update(&rows, &Default::default(), ids[0], 1, 32);
        assert!(index.ranges.is_empty());
    }
    #[test]
    fn settings_roundtrip() {
        let path =
            std::env::temp_dir().join(format!("TraceDesk-{}-prefs-test.json", std::process::id()));
        let spec = LayoutSpec {
            refresh_ms: 50,
            mode: 2,
            font: 2,
            cols: 13,
            size: 19,
            gap: 15,
            stripes: false,
            lower: true,
        };
        spec.persist(&path).unwrap();
        assert_eq!(LayoutSpec::parse(&std::fs::read(&path).unwrap()), spec);
        assert_eq!(LayoutSpec::parse(b"bad settings"), LayoutSpec::default());
        assert_eq!(
            LayoutSpec::parse(br#"{"cols":999,"font":8,"size":0}"#).cols,
            64
        );
        std::fs::remove_file(path).unwrap();
    }
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct LayoutSpec {
    pub refresh_ms: u64,
    mode: usize,
    cols: usize,
    lower: bool,
    font: usize,
    size: u8,
    gap: u8,
    stripes: bool,
}
impl Default for LayoutSpec {
    fn default() -> Self {
        Self {
            refresh_ms: 33,
            mode: 0,
            cols: 0,
            lower: false,
            font: 0,
            size: 14,
            gap: 10,
            stripes: true,
        }
    }
}
impl LayoutSpec {
    fn path() -> PathBuf {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
            .join("TraceDesk")
            .join("settings.json")
    }
    fn persist(&self, path: &std::path::Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
    fn parse(bytes: &[u8]) -> Self {
        let mut s: Self = serde_json::from_slice(bytes).unwrap_or_default();
        s.cols = s.cols.min(64);
        s.font = s.font.min(2);
        s.mode = s.mode.min(3);
        s.size = s.size.clamp(11, 21);
        s.gap = s.gap.clamp(6, 16);
        s.refresh_ms = s.refresh_ms.clamp(10, 500);
        s
    }
    fn load() -> Self {
        let path = Self::path();
        match std::fs::read(&path) {
            Ok(b) => Self::parse(&b),
            Err(_) => {
                let s = Self::default();
                let _ = s.persist(&path);
                s
            }
        }
    }
    fn advance(&self, ui: &Ui) -> f32 {
        ui.fonts(|f| f.glyph_width(&FontId::monospace(self.size as f32), '0'))
            .ceil()
            .clamp(6., 15.)
    }
    fn height(&self) -> f32 {
        (self.size + self.gap) as f32
    }
    fn columns(&self, split: bool) -> usize {
        if self.cols != 0 {
            self.cols.clamp(1, 64)
        } else if split {
            8
        } else {
            16
        }
    }
}
impl Dialogs {
    pub fn layout_dialog(&mut self, ctx: &Context) {
        if !self.prefs {
            return;
        }
        let mut apply = false;
        let reply = dialog("layout").show(ctx, |ui| {
            heading(
                ui,
                "显示设置",
                "报文视图与字节详情  /  保存后下次启动自动应用",
                1,
            );
            let s = &mut self.draft;
            ui.label("显示格式");
            ui.horizontal(|ui| {
                for (i, title) in ["HEX + ASCII", "ASCII", "UTF-8", "报文摘要"]
                    .iter()
                    .enumerate()
                {
                    if segment(ui, s.mode == i, title, 109.) {
                        s.mode = i
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("每行字节");
                for i in [0, 4, 8, 16, 32, 64] {
                    if segment(
                        ui,
                        s.cols == i,
                        &if i == 0 {
                            "自动".into()
                        } else {
                            i.to_string()
                        },
                        43.,
                    ) {
                        s.cols = i
                    }
                }
                let mut n = s.columns(self.split);
                if ui
                    .add(DragValue::new(&mut n).range(1..=64).speed(0.2))
                    .changed()
                {
                    s.cols = n
                }
            });
            ui.label(
                RichText::new("自动  ·  分栏 8 字节，合并 16 字节。右侧数值可输入 1–64。")
                    .color(DIM)
                    .size(12.),
            );
            ui.separator();
            ui.label("报文字体");
            ui.horizontal(|ui| {
                for (i, t) in ["Consolas", "Consolas Bold", "Courier New"]
                    .iter()
                    .enumerate()
                {
                    if segment(ui, s.font == i, t, 148.) {
                        s.font = i
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("字号");
                ui.add(Slider::new(&mut s.size, 11..=21).suffix(" px"));
                ui.add_space(18.);
                ui.label("行距");
                ui.add(Slider::new(&mut s.gap, 6..=16).suffix(" px"));
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.lower, "小写 HEX");
                ui.add_space(15.);
                ui.checkbox(&mut s.stripes, "交替行底色");
            });
            ui.horizontal(|ui| {
                ui.label("监控刷新间隔");
                ui.add(Slider::new(&mut s.refresh_ms, 10..=500).suffix(" ms"));
                ui.weak("不改变采集和写盘速率");
            });
            let (a, _) = ui.allocate_exact_size(vec2(462., 53.), Sense::hover());
            fill(ui, a, 9, NAV);
            mono(
                ui,
                a.left() + 14.,
                a.center().y,
                if s.lower {
                    "41 42 43 0d 0a 7e"
                } else {
                    "41 42 43 0D 0A 7E"
                },
                s.size as f32,
                WHITE,
            );
            mono(
                ui,
                a.right() - 115.,
                a.center().y,
                "ABC..~",
                s.size as f32,
                MINT,
            );
            ui.add_space(3.);
            ui.horizontal(|ui| {
                if action(ui, "恢复默认", false) {
                    *s = LayoutSpec::default()
                }
                ui.add_space(158.);
                if action(ui, "取消", false) {
                    self.prefs = false
                }
                if action(ui, "保存设置", true) {
                    apply = true
                }
            });
        });
        if apply {
            match self.draft.persist(&LayoutSpec::path()) {
                Ok(()) => {
                    if self.layout.font != self.draft.font {
                        setup(ctx, self.draft.font)
                    }
                    self.layout = self.draft.clone()
                }
                Err(e) => self.notice = format!("配置文件写入失败：{e}"),
            }
            self.prefs = false;
        }
        if reply.should_close() {
            self.prefs = false
        }
    }
}
#[derive(Default)]
pub struct LineIndex {
    ranges: std::collections::VecDeque<(usize, u64)>,
    width: usize,
    last: u64,
    end: usize,
}
impl LineIndex {
    fn update(
        &mut self,
        rows: &std::collections::VecDeque<Packet>,
        shown: &std::collections::VecDeque<u64>,
        base: u64,
        dir: usize,
        width: usize,
    ) {
        if width != self.width || shown.back().is_none_or(|&last| last < self.last) {
            self.ranges.clear();
            self.last = 0;
            self.end = 0;
            self.width = width;
        }
        let Some(&front) = shown.front() else { return };
        while self.ranges.front().is_some_and(|&(_, id)| id < front) {
            self.ranges.pop_front();
        }
        let first = shown.partition_point(|&id| id <= self.last);
        for &id in shown.range(first..) {
            self.last = id;
            let p = &rows[(id - base) as usize];
            if dir != 0 && (dir == 1) != p.rx {
                continue;
            }
            self.ranges.push_back((self.end, id));
            self.end += if width == 0 {
                1
            } else {
                p.data.len().div_ceil(width).max(1)
            };
        }
    }
}
pub struct Lane<'a> {
    pub indexes: &'a mut [LineIndex; 3],
    pub rows: &'a std::collections::VecDeque<Packet>,
    pub shown: &'a std::collections::VecDeque<u64>,
    pub base: u64,
    pub layout: &'a LayoutSpec,
    pub split: bool,
    pub follow: &'a mut bool,
    pub inspect: &'a mut Option<Packet>,
    pub selected: &'a mut Option<u64>,
    pub delta: bool,
}
impl Lane<'_> {
    pub fn lane(&mut self, ui: &mut Ui, rect: Rect, dir: usize) {
        let x = rect.left();
        let y = rect.top();
        let w = rect.width();
        let (fg, bg, title) = match dir {
            1 => (TEAL, GREEN, "接收 RX"),
            2 => (BLUE, ICE, "发送 TX"),
            _ => (TEXT, BG, ""),
        };
        let cols = self.layout.columns(self.split);
        let mode = self.layout.mode;
        let index = &mut self.indexes[dir];
        index.update(
            self.rows,
            self.shown,
            self.base,
            dir,
            if mode == 0 { cols } else { 0 },
        );
        let ranges = &index.ranges;
        let first_line = ranges.front().map_or(index.end, |p| p.0);
        let lines = index.end - first_line;
        let body = if self.split {
            fill(ui, r(x, y, w, 24.), 0, bg);
            text(
                ui,
                x + 8.,
                y + 12.,
                format!("{title}    {} 条", ranges.len()),
                13.,
                fg,
            );
            r(x, y + 25., w, (rect.height() - 25.).max(1.))
        } else {
            rect
        };
        if ranges.is_empty() {
            let mid = body.center();
            let pts = [
                (-48, 0),
                (-22, 0),
                (-14, -6),
                (-9, 5),
                (-2, -16),
                (6, 14),
                (13, -5),
                (20, 0),
                (48, 0),
            ];
            ui.painter().add(Shape::line(
                pts.into_iter()
                    .map(|(a, b)| pos2(mid.x + a as f32, mid.y - 26. + b as f32))
                    .collect(),
                Stroke::new(1.8, fg.gamma_multiply(0.6)),
            ));
            center(
                ui,
                body.translate(vec2(0., 17.)),
                if self.shown.is_empty() {
                    "等待报文"
                } else {
                    "没有匹配的报文"
                },
                14.,
                DIM,
            );
            return;
        }
        let mut inner = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("lane", dir)));
        inner.spacing_mut().item_spacing.y = 0.;
        let mut scroll = ScrollArea::both().auto_shrink([false, false]);
        let line_h = self.layout.height();
        if *self.follow {
            scroll = scroll.vertical_scroll_offset((lines as f32 * line_h - body.height()).max(0.))
        }
        let small = w < 461. && dir != 0;
        let prefix = if dir == 0 {
            165.
        } else if small {
            68.
        } else {
            115.
        };
        let prefix = prefix + if self.delta { 114. } else { 0. };
        let fs = self.layout.size as f32;
        let step = self.layout.advance(ui) * 3.;
        let full = if mode == 0 {
            w.max(prefix + cols as f32 * step + cols as f32 * self.layout.advance(ui) + 29.)
        } else {
            w
        };
        scroll.show_rows(&mut inner, line_h, lines, |u, range| {
            u.set_min_width(full);
            for i in range {
                let line = first_line + i;
                let idx = ranges.partition_point(|(start, _)| *start <= line) - 1;
                let (start, id) = ranges[idx];
                let p = &self.rows[(id - self.base) as usize];
                let offset = (line - start) * cols;
                let tint = if p.rx { TEAL } else { BLUE };
                let (row, response) = u.allocate_exact_size(vec2(full, line_h), Sense::click());
                if response.clicked() {
                    *self.follow = false;
                    *self.selected = Some(p.id);
                    if response.double_clicked() {
                        *self.inspect = Some(p.clone());
                    }
                }
                let selected = *self.selected == Some(p.id);
                let origin = row.left();
                let yy = row.center().y;
                if dir == 0 {
                    let alt = self.layout.stripes && i % 2 == 1;
                    fill(
                        u,
                        row,
                        0,
                        merged_row(p.rx, alt, response.hovered(), selected),
                    );
                    if selected {
                        fill(u, r(origin, row.top(), 3., line_h), 0, tint)
                    }
                } else if selected {
                    fill(u, row, 0, if p.rx { c(0xe8faf5) } else { ICE });
                    fill(u, r(origin, row.top(), 3., line_h), 0, tint)
                } else if response.hovered() {
                    fill(u, row, 0, BG)
                } else if idx % 2 == 1 && self.layout.stripes {
                    fill(u, row, 0, c(0xf6f9fd))
                }
                if offset == 0 {
                    let time = p
                        .time
                        .format(if small { "%S%.3f" } else { "%H:%M:%S%.3f" })
                        .to_string();
                    mono(
                        u,
                        origin + 11.,
                        yy,
                        time,
                        if small { 12. } else { 13. },
                        DIM,
                    );
                    if dir == 0 {
                        let badge = r(origin + 112., yy - 10., 34., 20.);
                        fill(u, badge, 5, if p.rx { GREEN } else { ICE });
                        center(u, badge, if p.rx { "RX" } else { "TX" }, 12., tint)
                    }
                } else {
                    mono(u, origin + 12., yy, format!("+{offset:04X}"), 12., SUB)
                }
                let data = &p.data[offset..p.data.len().min(offset + cols)];
                if self.delta && offset == 0 && idx > 0 {
                    mono(
                        u,
                        origin + prefix - 114.,
                        yy,
                        crate::studio::compare::elapsed(
                            &self.rows[(ranges[idx - 1].1 - self.base) as usize],
                            p,
                        ),
                        12.,
                        DIM,
                    );
                }
                let sx = origin + prefix;
                match mode {
                    0 => {
                        let value = hex(data);
                        mono(
                            u,
                            sx,
                            yy,
                            if self.layout.lower {
                                value.to_ascii_lowercase()
                            } else {
                                value
                            },
                            fs,
                            TEXT,
                        );
                        let ax = sx + cols as f32 * step + 9.;
                        fill(u, r(ax - 9., row.top() + 3., 1., line_h - 6.), 0, LINE);
                        mono(u, ax, yy, ascii(data), fs, tint);
                    }
                    1 => {
                        let advance = step / 3.;
                        let visible = u.clip_rect();
                        let first =
                            (((visible.left() - sx) / advance).max(0.) as usize).min(p.data.len());
                        let last = (((visible.right() - sx) / advance).ceil().max(0.) as usize)
                            .min(p.data.len());
                        u.set_min_width(p.data.len() as f32 * advance + prefix + 18.);
                        if first < last {
                            mono(
                                u,
                                sx + first as f32 * advance,
                                yy,
                                ascii(&p.data[first..last]),
                                fs,
                                TEXT,
                            );
                        }
                    }
                    2 => {
                        let val = String::from_utf8_lossy(&p.data)
                            .replace('\r', "\\r")
                            .replace('\n', "\\n");
                        let bounds = u.painter().text(
                            pos2(sx, yy),
                            Align2::LEFT_CENTER,
                            val,
                            FontId::monospace(fs),
                            TEXT,
                        );
                        u.set_min_width(bounds.width() + prefix + 18.);
                    }
                    _ => {
                        let n = ((w - prefix - 20.) / step) as usize;
                        let mut val = hex(&p.data[..p.data.len().min(n)]);
                        if p.data.len() > n {
                            val.push('…')
                        }
                        mono(u, sx, yy, val, fs, TEXT);
                    }
                }
                response.on_hover_text(format!(
                    "#{}  {}   {}   {} B",
                    p.id,
                    p.source,
                    p.time.format("%F %T%.3f"),
                    p.size()
                ));
            }
        });
    }
}
