use crate::{capture::*, style::*};
use eframe::egui::*;
use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Duration};
type Rows = VecDeque<Arc<Packet>>;
pub struct Desk {
    pub classic: bool,
    browser: crate::inventory::Browser,
    cfg: Config,
    ports: Vec<String>,
    session: Option<Session>,
    rows: Rows,
    filtered: Rows,
    snapshot: Option<Rows>,
    total: u64,
    rx: u64,
    tx: u64,
    lost: u64,
    selected: Option<Arc<Packet>>,
    follow: bool,
    prefs: bool,
    draft: LayoutSpec,
    layout: LayoutSpec,
    split: bool,
    export: Option<(usize, Rows)>,
    format: usize,
    dir: usize,
    query: String,
    send: String,
    raw: bool,
    notice: String,
    pair_open: bool,
    pair_error: String,
    a: String,
    b: String,
    status: crate::pairs::Status,
    confirm_remove: Option<crate::pairs::Pair>,
    preview: Option<PathBuf>,
    frame: u32,
    confirm: Option<Vec<Packet>>,
}
impl Desk {
    pub fn new(ctx: &Context, preview: Option<PathBuf>) -> Self {
        let layout = if cfg!(test) || preview.is_some() {
            LayoutSpec::default()
        } else {
            LayoutSpec::load()
        };
        setup(ctx, layout.font);
        let mut app = Self {
            classic: false,
            browser: Default::default(),
            cfg: Config {
                mode: 1,
                ..Default::default()
            },
            ports: vec![],
            session: None,
            rows: Rows::new(),
            filtered: Rows::new(),
            snapshot: None,
            total: 0,
            rx: 0,
            tx: 0,
            lost: 0,
            selected: None,
            follow: true,
            prefs: false,
            draft: layout.clone(),
            layout,
            split: true,
            export: None,
            format: 0,
            dir: 0,
            query: String::new(),
            send: String::new(),
            raw: true,
            notice: String::new(),
            pair_open: false,
            pair_error: String::new(),
            a: "11".into(),
            b: "12".into(),
            status: Default::default(),
            confirm_remove: None,
            preview,
            frame: 0,
            confirm: None,
        };
        if app.preview.is_some() && !std::env::args_os().any(|s| s == "--idle") {
            app.cfg.mode = 3;
            app.split = !std::env::args_os().any(|s| s == "--merged");
            for i in 0..26 {
                let mut p = demo(i);
                p.time -= chrono::Duration::milliseconds((25 - i) as i64 * 310);
                app.push(p)
            }
        }
        if app.preview.is_some() {
            if std::env::args_os().any(|s| s == "--settings") {
                app.prefs = true
            }
            if std::env::args_os().any(|s| s == "--export") {
                app.begin_export(1)
            }
            if std::env::args_os().any(|s| s == "--pair") {
                app.pair_open = true
            }
        }
        if app.preview.is_some() && std::env::args_os().any(|s| s == "--tree") {
            app.browser.refresh();
        }
        app.refresh();
        app
    }
    fn refresh(&mut self) {
        self.ports = devices(self.cfg.mode);
        if !self.ports.contains(&self.cfg.name) {
            self.cfg.name = self.ports.first().cloned().unwrap_or_default()
        }
    }
    fn push(&mut self, mut p: Packet) {
        self.total += 1;
        if p.id == 0 {
            p.id = self.total
        } else {
            self.total = self.total.max(p.id)
        }
        if p.rx {
            self.rx += p.len as u64
        } else {
            self.tx += p.len as u64
        }
        self.lost += p.lost as u64;
        if self.rows.len() == MAX {
            let removed = self.rows.pop_front().unwrap();
            if self.snapshot.is_none()
                && self
                    .filtered
                    .front()
                    .is_some_and(|p| Arc::ptr_eq(p, &removed))
            {
                self.filtered.pop_front();
            }
        }
        let p = Arc::new(p);
        if self.snapshot.is_none() && p.matches(self.dir, &self.query.trim().to_ascii_uppercase()) {
            self.filtered.push_back(p.clone());
            if self.follow {
                self.selected = Some(p.clone())
            }
        }
        self.rows.push_back(p)
    }
    fn clear(&mut self) {
        self.rows.clear();
        self.filtered.clear();
        self.snapshot = None;
        self.selected = None;
        self.total = 0;
        self.rx = 0;
        self.tx = 0;
        self.lost = 0
    }
    fn load_rows(&mut self, rows: Vec<Packet>) {
        self.clear();
        self.dir = 0;
        self.query.clear();
        self.follow = true;
        for p in rows {
            self.push(p)
        }
    }
    fn files(&mut self, open: bool) {
        let dialog = rfd::FileDialog::new().add_filter("TraceDesk", &["jsonl"]);
        if open {
            if self.session.is_some() {
                self.notice = "请先停止监控再打开文件。".into();
                return;
            }
            if let Some(path) = dialog.pick_file() {
                match load(&path) {
                    Ok(v) => {
                        if self.rows.is_empty() {
                            self.load_rows(v)
                        } else {
                            self.confirm = Some(v)
                        }
                    }
                    Err(e) => self.notice = e.to_string(),
                }
            }
        } else {
            self.begin_export(self.dir)
        }
    }
    fn begin_export(&mut self, dir: usize) {
        let data: Rows = self
            .filtered
            .iter()
            .filter(|p| dir == 0 || (dir == 1) == p.rx)
            .cloned()
            .collect();
        if data.is_empty() {
            self.notice = "当前筛选条件下没有可导出的报文。".into()
        } else {
            self.export = Some((dir, data))
        }
    }
    pub fn monitor(&self) -> Option<(usize, &str)> {
        self.session
            .as_ref()
            .map(|_| (self.cfg.mode, self.cfg.name.as_str()))
    }
    pub fn poll(&mut self, ctx: &Context) {
        if let Some(s) = &self.session {
            let batch: Vec<_> = s.input.try_iter().take(1024).collect();
            for record in batch {
                match record {
                    Ok(p) => self.push(p),
                    Err(e) => {
                        self.notice = format!("监控停止 · {e:#}");
                        self.session = None;
                        break;
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(35));
        }
    }
    fn side(&mut self, ui: &mut Ui, h: f32) {
        fill(ui, r(0., 0., 238., h), 0, NAV);
        fill(ui, r(20., 22., 36., 36.), 10, MINT);
        icon(ui, 38., 40., 1, NAV);
        text(ui, 68., 39., "TraceDesk", 24., WHITE);
        text(ui, 21., 93., "数据源", 13., SUB);
        let live = self.session.is_some();
        if !live
            && btn(
                ui,
                r(166., 80., 54., 26.),
                "refresh",
                "刷新",
                PANEL,
                SUB,
                99,
            )
        {
            self.refresh()
        }
        for (i, title) in MODES.iter().enumerate() {
            let rect = r(16., 116. + i as f32 * 44., 206., 39.);
            let active = self.cfg.mode == i;
            let response = click(ui, rect, title);
            let fg = if active {
                MINT
            } else if live {
                DIM
            } else {
                c(0xdce6f5)
            };
            if active {
                fill(ui, rect, 8, c(0x1b3c4e))
            } else if response.hovered() && !live {
                fill(ui, rect, 8, PANEL)
            }
            icon(ui, 37., rect.center().y, i, fg);
            text(ui, 59., rect.center().y, title, 15., fg);
            if active {
                ui.painter()
                    .circle_filled(pos2(201., rect.center().y), 3., MINT);
            }
            if response.clicked() && !live && !active {
                self.cfg.mode = i;
                self.cfg.name.clear();
                self.refresh()
            }
        }
        fill(ui, r(20., 306., 198., 1.), 0, PANEL);
        if btn(
            ui,
            r(112., 318., 106., 29.),
            "device-tree",
            "设备树",
            PANEL,
            MINT,
            2,
        ) {
            self.browser.refresh()
        }
        let mut fields = ui.new_child(UiBuilder::new().max_rect(r(20., 318., 198., 246.)));
        if live {
            fields.disable()
        }
        let u = &mut fields;
        text(
            u,
            21.,
            334.,
            if self.cfg.mode == 0 {
                "串口"
            } else {
                "监控通道"
            },
            13.,
            SUB,
        );
        let mut idx = self
            .ports
            .iter()
            .position(|s| *s == self.cfg.name)
            .unwrap_or(0);
        let labels: Vec<_> = self
            .ports
            .iter()
            .map(|v| self.browser.label(v).unwrap_or_else(|| v.clone()))
            .collect();
        combo(u, r(20., 351., 198., 35.), "port", &labels, &mut idx);
        if let Some(p) = self.ports.get(idx) {
            self.cfg.name = p.clone()
        }
        if self.cfg.mode == 0 {
            text(u, 21., 409., "波特率", 13., SUB);
            edit(
                u,
                r(20., 425., 198., 35.),
                "baud",
                &mut self.cfg.baud,
                "115200",
                true,
            );
            for (x, label) in [(21., "数据位"), (88., "校验"), (163., "停止位")] {
                text(u, x, 482., label, 12.5, SUB)
            }
            combo(
                u,
                r(20., 499., 59., 34.),
                "bits",
                &["5", "6", "7", "8"],
                &mut self.cfg.bits,
            );
            combo(
                u,
                r(86., 499., 67., 34.),
                "parity",
                &["无", "奇", "偶"],
                &mut self.cfg.parity,
            );
            combo(
                u,
                r(160., 499., 58., 34.),
                "stop",
                &["1", "2"],
                &mut self.cfg.stop,
            );
        } else {
            let msg = match self.cfg.mode {
                1 => ["实体串口需 TraceSerial。", "虚拟串口由 TracePair 监控。"],
                2 => ["监控 Bulk 和 Interrupt 传输。", "需安装 TraceUSB 驱动。"],
                _ => ["模拟温度查询和设备响应。", "演示不会访问硬件。"],
            };
            for (i, line) in msg.iter().enumerate() {
                text(u, 21., 416. + i as f32 * 24., line, 13., SUB)
            }
            if self.cfg.mode != 3 {
                text(u, 21., 474., "请用管理员权限打开程序。", 13., SUB)
            }
        }
        if btn(
            ui,
            r(20., h - 174., 198., 32.),
            "studio",
            "多会话工作区",
            PANEL,
            MINT,
            99,
        ) {
            self.classic = false;
        }
        let y = h - 130.;
        if btn(
            ui,
            r(20., y, 198., 43.),
            "capture",
            if live { "停止监控" } else { "开始监控" },
            if live { c(0xffc2bc) } else { MINT },
            NAV,
            if live { 9 } else { 3 },
        ) {
            if live {
                self.session = None
            } else if self.cfg.name.is_empty() {
                self.notice = "未发现可用通道。请检查设备连接或驱动，随后点击刷新。".into()
            } else {
                self.session = Some(Session::start(self.cfg.clone()));
                if self.snapshot.take().is_some() {
                    let q = self.query.trim().to_ascii_uppercase();
                    self.filtered = self
                        .rows
                        .iter()
                        .filter(|p| p.matches(self.dir, &q))
                        .cloned()
                        .collect();
                    self.selected = self.filtered.back().cloned();
                }
                self.follow = true
            }
        }
        fill(ui, r(20., h - 65., 198., 1.), 0, PANEL);
        if btn(
            ui,
            r(20., h - 51., 198., 36.),
            "pair",
            "虚拟串口管理",
            PANEL,
            WHITE,
            10,
        ) {
            self.open_pair()
        }
    }
    fn header(&mut self, ui: &Ui, w: f32) {
        let x = 260.;
        let span = w - x - 22.;
        text(ui, x, 24., "数据监视器", 18., TEXT);
        let (state, col, fg) = if self.snapshot.is_some() {
            ("显示暂停", c(0xffedcc), c(0x9b5300))
        } else if self.session.is_some() {
            ("监控中", GREEN, TEAL)
        } else if self.cfg.mode == 3 {
            ("演示模式", ICE, BLUE)
        } else {
            ("待监控", c(0xe1e8f2), DIM)
        };
        fill(ui, r(x + 106., 12., 84., 24.), 13, col);
        ui.painter().circle_filled(pos2(x + 118., 24.), 3.5, fg);
        text(ui, x + 127., 24., state, 12.5, fg);
        if btn(
            ui,
            r(w - 220., 9., 95., 30.),
            "open",
            "打开记录",
            WHITE,
            TEXT,
            6,
        ) {
            self.files(true)
        }
        if btn(
            ui,
            r(w - 118., 9., 96., 30.),
            "export",
            "导出记录",
            BLUE,
            WHITE,
            5,
        ) {
            self.files(false)
        }
        let card = span / 4.;
        fill(ui, r(x, 46., span, 33.), 8, WHITE);
        border(ui, r(x, 46., span, 33.), 8, LINE);
        for (i, (label, n, fg)) in [
            ("记录", self.rows.len() as u64, TEXT),
            ("接收 RX", self.rx, TEAL),
            ("发送 TX", self.tx, BLUE),
            ("丢帧", self.lost, c(0xb55d1a)),
        ]
        .into_iter()
        .enumerate()
        {
            let xx = x + i as f32 * card;
            if i != 0 {
                fill(ui, r(xx, 53., 1., 19.), 0, LINE)
            }
            text(ui, xx + 14., 62., label, 12.5, DIM);
            let val = if i == 1 || i == 2 {
                if n >= 1048576 {
                    format!("{:.2} MiB", n as f64 / 1048576.)
                } else if n >= 1024 {
                    format!("{:.1} KiB", n as f64 / 1024.)
                } else {
                    format!("{n} B")
                }
            } else {
                n.to_string()
            };
            mono(
                ui,
                xx + if i == 1 || i == 2 { 72. } else { 56. },
                63.,
                val,
                14.,
                fg,
            );
        }
    }
    fn table(&mut self, ui: &mut Ui, w: f32, end: f32) {
        let x = 260.;
        let width = w - x - 22.;
        let top = 87.;
        if btn(
            ui,
            r(w - 322., 9., 95., 30.),
            "prefs",
            "显示设置",
            WHITE,
            TEXT,
            1,
        ) {
            self.draft = self.layout.clone();
            self.prefs = true
        }
        let area = r(x, top, width, end - top);
        fill(ui, area, 10, WHITE);
        border(ui, area, 10, LINE);
        let mut changed = false;
        let left = x + 14.;
        let query_w = (width - 516.).clamp(163., 405.);
        fill(ui, r(left, top + 7., query_w, 34.), 7, WHITE);
        icon(ui, left + 16., top + 24., 4, DIM);
        let e = edit(
            ui,
            r(left + 30., top + 7., query_w - 30., 34.),
            "search",
            &mut self.query,
            "搜索 HEX、ASCII 或来源",
            false,
        );
        fill(ui, r(left + 29., top + 8., 3., 32.), 0, WHITE);
        border(
            ui,
            r(left, top + 7., query_w, 34.),
            7,
            if e.has_focus() { BLUE } else { LINE },
        );
        changed |= e.changed();
        let dx = left + query_w + 12.;
        fill(ui, r(dx, top + 7., 212., 34.), 7, BG);
        for (i, s) in ["分栏", "合并", "RX", "TX"].iter().enumerate() {
            let rect = r(dx + 3. + i as f32 * 53., top + 10., 52., 28.);
            let active = if self.split {
                i == 0
            } else {
                self.dir + 1 == i
            };
            if active {
                fill(ui, rect, 5, WHITE)
            }
            center(ui, rect, s, 13., if active { BLUE } else { DIM });
            if click(ui, rect, s).clicked() {
                self.split = i == 0;
                self.dir = i.saturating_sub(1);
                changed = true
            }
        }
        let right = w - 36.;
        let follow = r(right - 254., top + 7., 83., 34.);
        if click(ui, follow, "follow").clicked() {
            self.follow = !self.follow;
            changed = true
        }
        fill(
            ui,
            r(follow.left() + 2., top + 16., 28., 16.),
            8,
            if self.follow { BLUE } else { LINE },
        );
        ui.painter().circle_filled(
            pos2(
                follow.left() + if self.follow { 22. } else { 10. },
                top + 24.,
            ),
            5.5,
            WHITE,
        );
        text(ui, follow.left() + 37., top + 24., "跟随", 13., DIM);
        let frozen = self.snapshot.is_some();
        if btn(
            ui,
            r(right - 171., top + 7., 89., 34.),
            "freeze",
            if frozen { "恢复" } else { "暂停" },
            if frozen { ICE } else { WHITE },
            if frozen { BLUE } else { TEXT },
            if frozen { 3 } else { 8 },
        ) {
            self.snapshot = if frozen {
                None
            } else {
                Some(self.rows.clone())
            };
            changed = true
        }
        if btn(
            ui,
            r(right - 74., top + 7., 74., 34.),
            "clear",
            "清空",
            WHITE,
            TEXT,
            7,
        ) {
            self.clear()
        }
        let header = top + 47.;
        let q = self.query.trim().to_ascii_uppercase();
        let rows = self.snapshot.as_ref().unwrap_or(&self.rows);
        if changed {
            self.filtered = rows
                .iter()
                .filter(|p| p.matches(self.dir, &q))
                .cloned()
                .collect();
            self.selected = if self.follow {
                self.filtered.back().cloned()
            } else {
                None
            }
        }
        if self.split {
            let half = width / 2.;
            self.lane(ui, r(x + 1., header, half - 2., end - header - 3.), 1);
            self.lane(
                ui,
                r(x + half + 1., header, half - 2., end - header - 3.),
                2,
            );
            fill(
                ui,
                r(x + half - 0.5, header, 1., end - header - 2.),
                0,
                LINE,
            );
            return;
        }
        if self.layout.mode != 3 {
            self.lane(
                ui,
                r(x + 1., header, width - 2., end - header - 3.),
                self.dir,
            );
            return;
        }
        fill(ui, r(x + 1., header, width - 2., 33.), 0, c(0xf4f7fb));
        let ascii_x = x + width - (width * 0.18).clamp(100., 195.);
        let hex_x = x + 398.;
        let xs = [left, x + 72., x + 184., x + 294., x + 349., hex_x, ascii_x];
        for (xx, s) in xs.into_iter().zip([
            "序号",
            "时间",
            "来源",
            "方向",
            "字节",
            "数据  /  HEX",
            "ASCII",
        ]) {
            text(ui, xx, header + 16., s, 12.5, DIM)
        }
        let visible = &self.filtered;
        let body = r(x + 1., header + 33., width - 2., end - header - 36.);
        if visible.is_empty() {
            let mid = body.center();
            let y = mid.y - 40.;
            let stroke = Stroke::new(2., c(0x9fb7db));
            let pts = [
                (-69, 0),
                (-46, 0),
                (-39, -6),
                (-30, 6),
                (-21, 0),
                (-12, 0),
                (-4, -20),
                (5, 18),
                (13, -8),
                (22, 0),
                (39, 0),
                (46, -4),
                (54, 0),
                (69, 0),
            ];
            ui.painter().add(Shape::line(
                pts.into_iter()
                    .map(|(a, b)| pos2(mid.x + a as f32, y + b as f32))
                    .collect(),
                stroke,
            ));
            center(
                ui,
                body,
                if !rows.is_empty() {
                    "暂无匹配数据"
                } else if self.session.is_some() {
                    "正在监控"
                } else {
                    "等待监控"
                },
                15.,
                TEXT,
            );
            center(
                ui,
                body.translate(vec2(0., 26.)),
                if !rows.is_empty() {
                    "请调整搜索条件或方向筛选"
                } else if self.session.is_some() {
                    "正在等待设备数据"
                } else {
                    "选择左侧数据源并开始监控，或打开已有记录"
                },
                13.,
                DIM,
            );
            return;
        }
        let mut table = ui.new_child(UiBuilder::new().max_rect(body).id_salt("records"));
        table.spacing_mut().item_spacing.y = 0.;
        let mut scrolling = ScrollArea::vertical().auto_shrink([false, false]);
        if self.follow && !frozen {
            scrolling = scrolling
                .vertical_scroll_offset((visible.len() as f32 * 32. - body.height()).max(0.))
        }
        scrolling.show_rows(&mut table, 32., visible.len(), |u, range| {
            for i in range {
                let p = &visible[i];
                let (row, res) =
                    u.allocate_exact_size(vec2(u.available_width(), 32.), Sense::click());
                let yy = row.center().y;
                if res.clicked() {
                    self.selected = Some(p.clone());
                    self.follow = false
                }
                let selected = self.selected.as_ref().is_some_and(|s| Arc::ptr_eq(s, p));
                if self.dir == 0 {
                    let alt = self.layout.stripes && i % 2 == 1;
                    fill(u, row, 0, merged_row(p.rx, alt, res.hovered(), selected));
                    if selected {
                        fill(
                            u,
                            r(x + 1., row.top(), 3., 32.),
                            0,
                            if p.rx { TEAL } else { BLUE },
                        )
                    }
                } else if selected {
                    fill(u, row, 0, ICE);
                    fill(u, r(x + 1., row.top(), 3., 32.), 0, BLUE)
                } else if res.hovered() {
                    fill(u, row, 0, BG)
                } else if i % 2 == 1 && self.layout.stripes {
                    fill(u, row, 0, c(0xf9fbfe))
                }
                let cells = [
                    p.id.to_string(),
                    p.time.format("%H:%M:%S%.3f").to_string(),
                    p.source.clone(),
                    String::new(),
                    p.size(),
                    {
                        let limit = ((ascii_x - hex_x - 18.) / 24.) as usize;
                        let mut s = hex(&p.data[..p.data.len().min(limit)]);
                        if p.data.len() > limit {
                            s.push_str(" …")
                        }
                        s
                    },
                    {
                        let limit = ((x + width - ascii_x - 26.) / 8.) as usize;
                        let mut s = ascii(&p.data[..p.data.len().min(limit)]);
                        if p.data.len() > limit {
                            s.push('…')
                        }
                        s
                    },
                ];
                for (j, s) in cells.iter().enumerate() {
                    if j == 3 {
                        let badge = r(xs[j] - 2., yy - 10., 32., 20.);
                        fill(u, badge, 5, if p.rx { GREEN } else { ICE });
                        center(
                            u,
                            badge,
                            if p.rx { "RX" } else { "TX" },
                            12.,
                            if p.rx { TEAL } else { BLUE },
                        );
                        continue;
                    }
                    let clip = Rect::from_min_max(
                        pos2(xs[j], row.top()),
                        pos2(
                            xs.get(j + 1).copied().unwrap_or(x + width - 6.) - 6.,
                            row.bottom(),
                        ),
                    );
                    u.painter()
                        .with_clip_rect(clip.intersect(u.clip_rect()))
                        .text(
                            pos2(xs[j], yy),
                            Align2::LEFT_CENTER,
                            s,
                            FontId::monospace(14.),
                            if j == 5 || j == 2 { TEXT } else { DIM },
                        );
                }
                res.on_hover_text(format!(
                    "{}   {}   {} B",
                    p.source,
                    p.time.format("%F %T%.3f"),
                    p.size()
                ));
            }
        });
    }
    fn details(&mut self, ui: &mut Ui, w: f32, h: f32, y: f32) {
        let width = w - 282.;
        let x = 260.;
        let bottom = h - if self.cfg.mode == 0 { 81. } else { 20. };
        fill(ui, r(x, y, width, bottom - y), 10, NAV);
        text(ui, x + 17., y + 24., "字节详情", 15., WHITE);
        if let Some(p) = &self.selected {
            mono(
                ui,
                x + 99.,
                y + 25.,
                format!(
                    "#{}   {}   {} B   {:.20}   {}",
                    p.id,
                    if p.rx { "RX" } else { "TX" },
                    p.size(),
                    p.source,
                    p.time.format("%H:%M:%S%.3f")
                ),
                14.,
                MINT,
            );
            if btn(
                ui,
                r(w - 130., y + 10., 92., 29.),
                "copy",
                "复制 HEX",
                PANEL,
                WHITE,
                99,
            ) {
                ui.ctx().copy_text(hex(&p.data))
            }
        }
        let cols = self.layout.columns(self.split).max(1);
        let cell = ((width - 115.) / (4 * cols + 1) as f32).clamp(self.layout.advance(ui), 16.);

        let detail_rect = r(x + 8., y + 44., width - 16., bottom - y - 51.);
        let mut detail_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(detail_rect)
                .id_salt("byte_columns"),
        );
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(&mut detail_ui, |ui| {
                let x = ui.cursor().min.x - 8.;
                let start = x + 82.;
                let asciix = start + cell * (3 * cols + 1) as f32;
                let width = width.max(asciix - x + cols as f32 * self.layout.advance(ui) + 28.);
                ui.set_min_width(width - 16.);
                mono(ui, x + 16., y + 58., "OFFSET", 12., SUB);
                for i in 0..cols {
                    mono(
                        ui,
                        start + i as f32 * cell * 3.,
                        y + 58.,
                        format!("{i:02X}"),
                        13.,
                        SUB,
                    )
                }
                mono(ui, asciix, y + 58., "ASCII", 13., SUB);
                fill(ui, r(x + 16., y + 73., width - 32., 1.), 0, PANEL);
                let body = r(x + 10., y + 78., width - 20., bottom - y - 85.);
                if let Some(p) = &self.selected {
                    let mut details =
                        ui.new_child(UiBuilder::new().max_rect(body).id_salt("details"));
                    details.spacing_mut().item_spacing.y = 0.;
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show_rows(
                            &mut details,
                            self.layout.height(),
                            p.data.len().div_ceil(cols),
                            |u, range| {
                                for i in range {
                                    let (row, _) = u.allocate_exact_size(
                                        vec2(u.available_width(), self.layout.height()),
                                        Sense::hover(),
                                    );
                                    let yy = row.center().y;
                                    let data = &p.data[i * cols..p.data.len().min(i * cols + cols)];
                                    mono(
                                        u,
                                        x + 16.,
                                        yy,
                                        format!("{:04X}", i * cols),
                                        14.,
                                        c(0x8199bb),
                                    );
                                    for (j, b) in data.iter().enumerate() {
                                        mono(
                                            u,
                                            start + j as f32 * cell * 3.,
                                            yy,
                                            if self.layout.lower {
                                                format!("{b:02x}")
                                            } else {
                                                format!("{b:02X}")
                                            },
                                            self.layout.size as f32,
                                            if j % 16 < 8 { WHITE } else { c(0xa8c6ff) },
                                        )
                                    }
                                    mono(u, asciix, yy, ascii(data), self.layout.size as f32, MINT);
                                }
                            },
                        );
                } else {
                    text(ui, x + 17., y + 99., "选择一条记录查看完整数据", 13., SUB)
                }
            });
        if self.cfg.mode == 0 {
            let yy = h - 64.;
            if btn(
                ui,
                r(x, yy, 84., 42.),
                "format",
                if self.raw { "HEX    " } else { "UTF-8    " },
                WHITE,
                TEXT,
                99,
            ) {
                self.raw = !self.raw
            }
            ui.painter().add(Shape::line(
                vec![
                    pos2(x + 63., yy + 19.),
                    pos2(x + 67., yy + 23.),
                    pos2(x + 71., yy + 19.),
                ],
                Stroke::new(1.6, DIM),
            ));
            edit(
                ui,
                r(x + 93., yy, width - 196., 42.),
                "send-data",
                &mut self.send,
                if self.raw {
                    "输入十六进制字节，例如 01 03 00 FF"
                } else {
                    "输入 UTF-8 文本"
                },
                false,
            );
            if self.session.is_none() {
                fill(ui, r(w - 116., yy, 94., 42.), 8, LINE);
                center(ui, r(w - 116., yy, 94., 42.), "发送", 14., DIM)
            } else if btn(
                ui,
                r(w - 116., yy, 94., 42.),
                "send",
                "发送",
                BLUE,
                WHITE,
                99,
            ) {
                match payload(&self.send, self.raw) {
                    Ok(data) => {
                        if self.session.as_ref().unwrap().send.try_send(data).is_err() {
                            self.notice = "发送队列已满或端口已关闭".into()
                        }
                    }
                    Err(e) => self.notice = e.to_string(),
                }
            }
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
        if changed {
            self.refresh()
        }
        changed
    }
    fn dialogs(&mut self, ctx: &Context) {
        if let Some((mode, name)) = self.browser.show(ctx, self.session.is_some()) {
            if devices(mode).contains(&name) {
                self.cfg.mode = mode;
                self.cfg.name = name;
                self.refresh()
            } else {
                self.notice = "设备已移除，请刷新设备树。".into()
            }
        }
        self.export_dialog(ctx);
        self.layout_dialog(ctx);
        self.pair_dialog(ctx);
        if self.confirm.is_some() {
            dialog("confirm").show(ctx, |ui| {
                heading(ui, "打开记录", "当前未导出的数据会被替换。", 6);
                ui.horizontal(|ui| {
                    if action(ui, "替换记录", true) {
                        let v = self.confirm.take().unwrap();
                        self.load_rows(v)
                    }
                    if action(ui, "取消", false) {
                        self.confirm = None
                    }
                });
            });
        }
        if !self.notice.is_empty() {
            dialog("notice").show(ctx, |ui| {
                heading(ui, "TraceDesk", "操作提示", 1);
                ui.add_space(8.);
                ui.label(&self.notice);
                ui.add_space(10.);
                if action(ui, "知道了", true) {
                    self.notice.clear()
                }
            });
        }
    }
}
impl Desk {
    pub fn draw(&mut self, ctx: &Context) {
        self.poll(ctx);
        CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| {
                let (w, h) = (ui.available_width(), ui.available_height());
                let lower = h - if self.cfg.mode == 0 { 81. } else { 20. };
                let ideal = lower - (h * 0.204).clamp(141., 243.);
                let start = if self.split || self.layout.mode != 3 {
                    185. + ((ideal - 185.) / self.layout.height()).floor() * self.layout.height()
                } else {
                    184. + ((ideal - 184.) / 32.).floor() * 32.
                };
                self.side(ui, h);
                self.header(ui, w);
                self.table(ui, w, start - 14.);
                self.details(ui, w, h, start);
            });
        self.dialogs(ctx);
    }
}
impl Desk {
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
    fn paint(app: &mut Desk, ctx: &Context, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(r(0., 0., 1280., 828.)),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |c| app.draw(c));
    }
    fn click_at(app: &mut Desk, ctx: &Context, x: f32, y: f32) {
        let pos = pos2(x, y);
        paint(app, ctx, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            paint(
                app,
                ctx,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }
    #[test]
    fn open_device_browser() {
        let ctx = Context::default();
        let mut d = Desk::new(&ctx, None);
        paint(&mut d, &ctx, vec![]);
        click_at(&mut d, &ctx, 158., 333.);
        assert!(d.browser.open);
        paint(&mut d, &ctx, vec![]);
    }
    #[test]
    fn gui() {
        let ctx = Context::default();
        let mut d = Desk::new(&ctx, None);
        paint(&mut d, &ctx, vec![]);
        assert_eq!(d.cfg.mode, 1);
        d.cfg.mode = 0;
        d.refresh();
        paint(&mut d, &ctx, vec![]);
        click_at(&mut d, &ctx, 289., 783.);
        assert!(!d.raw);
        click_at(&mut d, &ctx, 85., 266.);
        assert_eq!(d.cfg.mode, 3);
        click_at(&mut d, &ctx, 125., 712.);
        assert!(d.session.is_some());
        std::thread::sleep(Duration::from_millis(180));
        paint(&mut d, &ctx, vec![]);
        assert!(d.rx > 0 && d.tx > 0);
        click_at(&mut d, &ctx, 1120., 116.);
        assert!(d.snapshot.is_some());
        click_at(&mut d, &ctx, 812., 116.);
        assert_eq!(d.dir, 1);
        assert_eq!(d.filtered.len(), 1);
        click_at(&mut d, &ctx, 125., 712.);
        assert!(d.session.is_none());
        click_at(&mut d, &ctx, 1200., 116.);
        assert!(d.rows.is_empty());
        click_at(&mut d, &ctx, 85., 795.);
        assert!(d.pair_open);
    }
    #[test]
    fn exports_and_layout() {
        let ctx = Context::default();
        let mut d = Desk::new(&ctx, None);
        d.cfg.mode = 3;
        d.refresh();
        d.push(Packet::new("DEMO", false, vec![1, 2, 3]));
        d.push(Packet::new("DEMO", true, vec![0, 255, 65]));
        d.push(Packet::new("DEMO", false, vec![0x41, 0, 10]));
        paint(&mut d, &ctx, vec![]);
        assert_eq!(d.layout.columns(d.split), 8);
        click_at(&mut d, &ctx, 773., 117.);
        assert!(!d.split);
        assert_eq!(d.layout.columns(d.split), 16);
        for n in [1, 5, 16, 64] {
            d.layout.cols = n;
            paint(&mut d, &ctx, vec![])
        }
        click_at(&mut d, &ctx, 721., 116.);
        assert!(d.split);
        click_at(&mut d, &ctx, 692., 150.);
        assert_eq!(d.export.as_ref().unwrap().0, 1);
        d.export = None;
        let path = std::env::temp_dir().join(format!("tracedesk-export-{}", std::process::id()));
        for dir in 0..3 {
            d.begin_export(dir);
            let (_, data) = d.export.take().unwrap();
            assert_eq!(data.len(), [3, 1, 2][dir]);
            for kind in 0..5 {
                save(&path, kind, data.iter().map(Arc::as_ref)).unwrap();
                let bytes = std::fs::read(&path).unwrap();
                match kind {
                    0 => assert_eq!(load(&path).unwrap().len(), data.len()),
                    1 => assert_eq!(
                        std::str::from_utf8(&bytes).unwrap().lines().count(),
                        data.len() + 1
                    ),
                    2 if dir == 1 => assert_eq!(bytes, b"00 FF 41\n"),
                    3 if dir == 1 => assert_eq!(bytes, b"..A\n"),
                    4 => assert_eq!(
                        bytes,
                        [
                            vec![1, 2, 3, 0, 255, 65, 65, 0, 10],
                            vec![0, 255, 65],
                            vec![1, 2, 3, 65, 0, 10]
                        ][dir]
                    ),
                    _ => {}
                }
            }
        }
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn settings_roundtrip() {
        let path =
            std::env::temp_dir().join(format!("TraceDesk-{}-prefs-test.json", std::process::id()));
        let spec = LayoutSpec {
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
    #[test]
    fn limit() {
        let ctx = Context::default();
        let mut d = Desk::new(&ctx, None);
        for i in 0..10004 {
            d.push(demo(i))
        }
        assert_eq!(d.rows.len(), 10000);
        assert_eq!(d.rows[0].id, 5);
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
struct LayoutSpec {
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
impl Desk {
    fn layout_dialog(&mut self, ctx: &Context) {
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
    fn export_dialog(&mut self, ctx: &Context) {
        let Some((dir, data)) = &self.export else {
            return;
        };
        let label = ["合并", "接收 RX", "发送 TX"][*dir];
        let mut close = false;
        let reply = dialog("export-data").show(ctx, |ui| {
            let count: usize = data.iter().map(|p| p.data.len()).sum();
            heading(
                ui,
                &format!("导出报文  ·  {label}"),
                &format!(
                    "当前筛选快照   /   {} 条报文   /   {} 字节",
                    data.len(),
                    count
                ),
                5,
            );
            if data.iter().any(|p| p.len as usize > p.data.len()) {
                ui.colored_label(c(0xab4c12), "包含截断报文，仅保存实际捕获的字节。");
            }
            ui.add_space(8.);
            for (i, (title, _, hint)) in FORMATS.iter().enumerate() {
                let (row, res) = ui.allocate_exact_size(vec2(462., 46.), Sense::click());
                let on = self.format == i;
                fill(
                    ui,
                    row,
                    8,
                    if on {
                        ICE
                    } else if res.hovered() {
                        BG
                    } else {
                        WHITE
                    },
                );
                border(ui, row, 8, if on { c(0x94b3ff) } else { LINE });
                let y = row.center().y;
                let x = row.left();
                ui.painter().circle_stroke(
                    pos2(x + 19., y),
                    7.,
                    Stroke::new(1.5, if on { BLUE } else { SUB }),
                );
                if on {
                    ui.painter().circle_filled(pos2(x + 19., y), 4., BLUE);
                }
                mono(ui, x + 37., y, title, 15., if on { BLUE } else { TEXT });
                text(ui, x + 115., y, hint, 13., DIM);
                if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.format = i
                }
            }
            ui.add_space(6.);
            ui.horizontal(|ui| {
                ui.add_space(250.);
                if action(ui, "取消", false) {
                    close = true
                }
                if action(ui, "选择保存位置", true) {
                    let (title, ext, _) = FORMATS[self.format];
                    let filename = format!(
                        "TraceDesk-{}-{}-{}.{}",
                        ["ALL", "RX", "TX"][*dir],
                        chrono::Local::now().format("%Y%m%d-%H%M%S"),
                        title,
                        ext
                    );
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter(title, &[ext])
                        .set_file_name(filename)
                        .save_file()
                    {
                        if let Err(e) = save(&path, self.format, data.iter().map(Arc::as_ref)) {
                            self.notice = e.to_string()
                        }
                        close = true
                    }
                }
            });
        });
        if close || reply.should_close() {
            self.export = None
        }
    }
    fn lane(&mut self, ui: &mut Ui, rect: Rect, dir: usize) {
        let x = rect.left();
        let y = rect.top();
        let w = rect.width();
        let (fg, bg, title, button) = match dir {
            1 => (TEAL, GREEN, "接收  RX", "导出 RX"),
            2 => (BLUE, ICE, "发送  TX", "导出 TX"),
            _ => (TEXT, BG, "按时间合并", "导出全部"),
        };
        fill(ui, r(x, y, w, 33.), 0, bg);
        text(ui, x + 13., y + 16., title, 14., fg);
        let label = format!("lane-{dir}");
        if btn(
            ui,
            r(x + w - 105., y + 3., 94., 27.),
            &label,
            button,
            WHITE,
            fg,
            5,
        ) {
            self.begin_export(dir)
        }
        let cols = self.layout.columns(self.split);
        let mode = self.layout.mode;
        let mut ranges = Vec::with_capacity(self.filtered.len());
        let mut lines = 0;
        for p in &self.filtered {
            if dir != 0 && (dir == 1) != p.rx {
                continue;
            }
            let n = if mode == 0 {
                p.data.len().div_ceil(cols).max(1)
            } else {
                1
            };
            ranges.push((lines, p));
            lines += n;
        }
        text(
            ui,
            x + 107.,
            y + 16.,
            format!("{} 条", ranges.len()),
            13.,
            fg,
        );
        let body = r(x, y + 34., w, rect.height() - 34.);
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
                if self.rows.is_empty() {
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
        if self.follow && self.snapshot.is_none() {
            scroll = scroll.vertical_scroll_offset((lines as f32 * line_h - body.height()).max(0.))
        }
        let small = w < 461.;
        let prefix = if dir == 0 {
            165.
        } else if small {
            68.
        } else {
            115.
        };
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
                let idx = ranges.partition_point(|(start, _)| *start <= i) - 1;
                let (start, p) = ranges[idx];
                let offset = (i - start) * cols;
                let tint = if p.rx { TEAL } else { BLUE };
                let (row, response) = u.allocate_exact_size(vec2(full, line_h), Sense::click());
                if response.clicked() {
                    self.follow = false;
                    self.selected = Some(p.clone())
                }
                let selected = self.selected.as_ref().is_some_and(|q| Arc::ptr_eq(p, q));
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
                    1 | 2 => {
                        let val = if mode == 1 {
                            ascii(&p.data)
                        } else {
                            String::from_utf8_lossy(&p.data)
                                .replace('\r', "\\r")
                                .replace('\n', "\\n")
                        };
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
