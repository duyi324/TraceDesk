mod serial;
mod views;
use views::{Recorder, StreamView, VIEWS};
mod analysis;
pub(crate) mod compare;
mod decoder;
mod diagnostics;
mod history;
mod laboratory;
mod layout;
mod navigation;
mod playback;
mod timeline;
mod workspace;
use crate::{
    capture::*,
    dialogs::Dialogs,
    inventory::{self, Node},
    net,
    style::*,
};
use eframe::egui::*;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
const RED: Color32 = c(0xb22d39);
const DEMO: &str = "demo";
fn fade(age: f32) -> f32 {
    ((5. - age) * 0.5).clamp(0., 1.)
}
fn mix(base: Color32, accent: Color32, t: f32) -> Color32 {
    let k = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(
        k(base.r(), accent.r()),
        k(base.g(), accent.g()),
        k(base.b(), accent.b()),
    )
}
#[derive(Default)]
struct Tree {
    last_click: Option<(Id, f64, Pos2)>,
    rows: Vec<Node>,
    recent: HashMap<String, (Instant, bool)>,
    selected: Option<Node>,
    ready: bool,
    only_active: bool,
    filter: usize,
    search: String,
    fold: HashSet<String>,
    tab: usize,
    jump: bool,
    events: VecDeque<(String, bool, Node)>,
}
impl Tree {
    fn update(&mut self, mut rows: Vec<Node>, now: Instant) {
        let known: HashSet<_> = self.rows.iter().map(|n| n.id.as_str()).collect();
        let current: HashSet<_> = rows.iter().map(|n| n.id.as_str()).collect();
        let mut gone = vec![];
        if self.ready {
            let mut changed = false;
            for (i, n) in self.rows.iter().enumerate() {
                if !current.contains(n.id.as_str()) {
                    if !self.removed(&n.id) {
                        self.recent.insert(n.id.clone(), (now, false));
                        self.events.push_front((
                            chrono::Local::now().format("%H:%M:%S").to_string(),
                            false,
                            n.clone(),
                        ));
                        changed = true
                    }
                    gone.push((i, n.clone()));
                }
            }
            for n in &rows {
                if !known.contains(n.id.as_str()) || self.removed(&n.id) {
                    self.recent.insert(n.id.clone(), (now, true));
                    self.events.push_front((
                        chrono::Local::now().format("%H:%M:%S").to_string(),
                        true,
                        n.clone(),
                    ));
                    changed = true;
                    let mut parent = &n.parent;
                    for _ in 0..32 {
                        if parent.is_empty() {
                            break;
                        }
                        self.fold.remove(parent);
                        let Some(p) = rows.iter().find(|p| p.id == *parent) else {
                            break;
                        };
                        parent = &p.parent;
                    }
                }
            }
            if changed {
                self.jump = true;
                for label in ["串口", "USB 拓扑", "网络"] {
                    self.fold.remove(label);
                }
            }
            self.events.truncate(100);
        }
        for (i, n) in gone {
            rows.insert(i.min(rows.len()), n)
        }
        if let Some(n) = rows
            .iter()
            .find(|n| self.selected.as_ref().is_some_and(|s| s.id == n.id))
        {
            self.selected = Some(n.clone())
        }
        self.ready = true;
        self.rows = rows;
    }
    fn removed(&self, id: &str) -> bool {
        self.recent.get(id).is_some_and(|v| !v.1)
    }
    fn expire(&mut self, now: Instant) {
        if self.recent.is_empty() {
            return;
        }
        self.rows.retain(|n| {
            !self
                .recent
                .get(&n.id)
                .is_some_and(|(t, on)| !*on && now.duration_since(*t).as_secs() >= 5)
        });
        self.recent
            .retain(|_, (t, _)| now.duration_since(*t).as_secs() < 5);
    }
    fn live(&self, id: &str) -> Option<&Node> {
        self.rows.iter().find(|n| n.id == id && !self.removed(id))
    }
    fn panel(&mut self, ui: &mut Ui, active: &HashSet<String>) -> Option<Node> {
        let mut open = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("设备浏览器").size(17.).strong().color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let num = active.iter().filter(|id| id.as_str() != DEMO).count();
                if num == 0 && !self.only_active {
                    ui.weak(format!(
                        "{} 在线",
                        self.rows.iter().filter(|n| !self.removed(&n.id)).count()
                    ));
                } else if ui
                    .selectable_label(
                        self.only_active,
                        RichText::new(format!("监控中 {num}")).color(TEAL),
                    )
                    .on_hover_text("切换只看正在监控的设备")
                    .clicked()
                {
                    self.only_active = !self.only_active;
                    self.filter = 0;
                    self.search.clear();
                }
            });
        });
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 3. * ui.spacing().item_spacing.x) / 4.;
            for (i, v) in ["全部", "USB", "串口", "网络"].iter().enumerate() {
                if segment(ui, self.filter == i, v, w) {
                    self.only_active = false;
                    self.filter = i
                }
            }
        });
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text("搜索名称、VID、PID、COM …")
                .desired_width(f32::INFINITY)
                .margin(vec2(8., 6.)),
        );
        let q = self.search.trim().to_uppercase();
        let parents: HashSet<_> = self.rows.iter().map(|n| n.parent.as_str()).collect();
        let mut list = vec![];
        for (g, label) in [(2, "串口"), (1, "USB 拓扑"), (3, "网络")] {
            if self.filter != 0 && self.filter != g {
                continue;
            }
            let mut hidden = None;
            let mut group = vec![];
            for n in &self.rows {
                if self.only_active && (!active.contains(&n.id) || (g == 1 && !n.port.is_empty())) {
                    continue;
                }
                if !(match g {
                    2 => !n.port.is_empty(),
                    3 => n.net.is_some(),
                    _ => {
                        n.net.is_none()
                            && (n.port.is_empty()
                                || n.id.starts_with("USB\\")
                                || !n.parent.is_empty())
                    }
                }) {
                    continue;
                }
                if !q.is_empty() {
                    if !format!(
                        "{} {} {} {} {} {} {}",
                        n.title(),
                        n.id,
                        n.name,
                        n.hw,
                        n.manufacturer,
                        n.peer,
                        n.channel
                    )
                    .to_uppercase()
                    .contains(&q)
                    {
                        continue;
                    }
                } else if g == 1 && !self.only_active {
                    if hidden.is_some_and(|d| d < n.depth) {
                        continue;
                    }
                    hidden = self.fold.contains(&n.id).then_some(n.depth);
                }
                group.push((g, label, Some(n), 0));
            }
            if !group.is_empty() {
                list.push((g, label, None, group.len()));
                if self.only_active || !self.fold.contains(label) || !q.is_empty() {
                    list.extend(group)
                }
            }
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt(("tree", self.filter, self.only_active, &q))
            .auto_shrink([false, false]);
        let h = 29.;
        ui.spacing_mut().item_spacing.y = 1.;
        if self.jump {
            if let Some(i) = list
                .iter()
                .position(|(_, _, n, _)| n.is_some_and(|n| self.recent.contains_key(&n.id)))
            {
                scroll = scroll.vertical_scroll_offset((i as f32 - 2.).max(0.) * (h + 1.));
            }
            self.jump = false
        }
        if list.is_empty() {
            ui.weak(if self.ready {
                "没有匹配设备"
            } else {
                "正在读取设备…"
            });
        }
        let prior = if ui.input(|i| i.pointer.any_click()) {
            self.last_click.take()
        } else {
            None
        };
        scroll.show_rows(ui, h, list.len(), |ui, range| {
            for i in range {
                let (g, label, node, count) = list[i];
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                let x = rect.left();
                let y = rect.center().y;
                let Some(n) = node else {
                    fill(ui, rect, 5, BG);
                    icon(ui, x + 15., y, [0, 2, 0, 1][g], BLUE);
                    text(ui, x + 32., y, format!("{label}    {count}"), 14., TEXT);
                    text(
                        ui,
                        rect.right() - 20.,
                        y,
                        if self.fold.contains(label) {
                            "+"
                        } else {
                            "−"
                        },
                        14.,
                        DIM,
                    );
                    if ui.interact(rect, ui.id().with(g), Sense::click()).clicked()
                        && !self.fold.remove(label)
                    {
                        self.fold.insert(label.into());
                    }
                    continue;
                };
                let id = ui.id().with((g, &n.id));
                let left = x + if g == 1 {
                    (n.depth.min(8) * 13) as f32
                } else {
                    0.
                };
                let branch = g == 1 && parents.contains(n.id.as_str()) && q.is_empty();
                let mut hit = rect;
                if branch {
                    hit.min.x = left + 21.;
                }
                let res = ui.interact(hit, id, Sense::click());
                let selected = self.selected.as_ref().is_some_and(|s| s.id == n.id);
                let mut bg = if selected {
                    ICE
                } else if res.hovered() {
                    BG
                } else {
                    WHITE
                };
                let mut fg = if selected { BLUE } else { TEXT };
                let mut prefix = "";
                if let Some((time, added)) = self.recent.get(&n.id) {
                    let t = fade(time.elapsed().as_secs_f32());
                    bg = mix(bg, if *added { c(0xa8f0ce) } else { c(0xffb8ba) }, t);
                    if *added {
                        fg = mix(fg, TEAL, t);
                        prefix = "+ "
                    } else {
                        bg = mix(WHITE, c(0xffb8ba), t);
                        fg = mix(WHITE, RED, t);
                        prefix = "− "
                    }
                }
                fill(ui, rect, 4, bg);
                if selected && self.recent.get(&n.id).is_none_or(|v| v.1) {
                    fill(ui, r(x, rect.top() + 4., 3., h - 8.), 1, BLUE)
                }
                if branch {
                    let a = r(left, rect.top(), 21., h);
                    center(
                        ui,
                        a,
                        if self.fold.contains(&n.id) {
                            "+"
                        } else {
                            "−"
                        },
                        15.,
                        fg,
                    );
                    if ui.interact(a, id.with("expand"), Sense::click()).clicked()
                        && !self.fold.remove(&n.id)
                    {
                        self.fold.insert(n.id.clone());
                    }
                } else {
                    ui.painter().circle_filled(
                        pos2(left + 12., y),
                        3.,
                        if !n.channel.is_empty() && self.recent.get(&n.id).is_none_or(|v| v.1) {
                            TEAL
                        } else {
                            mix(bg, fg, 0.45)
                        },
                    );
                }
                let title = if !n.peer.is_empty() {
                    let badge = r(left + 4., y - 10., 39., 20.);
                    fill(ui, badge, 5, c(0xeee9ff));
                    center(ui, badge, "虚拟", 12., c(0x6742bf));
                    format!("{}  ↔  {}", n.port, n.peer)
                } else if g == 2 {
                    format!(
                        "{}    {}",
                        n.port,
                        n.name.trim_end_matches(&format!("({})", n.port))
                    )
                } else if g == 3 {
                    format!("{}   ·   {}", n.name, n.problem)
                } else {
                    n.title()
                };
                let mut label_rect = rect;
                if active.contains(n.id.as_str()) {
                    let badge = r(rect.right() - 68., y - 10., 60., 20.);
                    fill(ui, badge, 6, TEAL);
                    center(ui, badge, "● 监控中", 11.5, WHITE);
                    label_rect.max.x = badge.left() - 3.;
                }
                ui.painter()
                    .with_clip_rect(label_rect.intersect(ui.clip_rect()))
                    .text(
                        pos2(left + if n.peer.is_empty() { 23. } else { 49. }, y),
                        Align2::LEFT_CENTER,
                        format!("{prefix}{title}"),
                        FontId::proportional(13.5),
                        fg,
                    );
                if res.clicked() {
                    self.selected = Some(n.clone());
                    self.tab = 0;
                    if let Some(pos) = res.interact_pointer_pos() {
                        let now = ui.input(|i| i.time);
                        let key = id.with(self.filter);
                        if self.recent.get(&n.id).is_none_or(|v| v.1) {
                            let double = prior.is_some_and(|(prev, t, point)| {
                                prev == key && now - t <= 0.35 && point.distance(pos) <= 6.
                            });
                            if double {
                                open = Some(n.clone())
                            } else {
                                self.last_click = Some((key, now, pos))
                            }
                        }
                    }
                }
                res.on_hover_text(format!("{}\n{}\n{}", n.title(), n.ids(), n.id));
            }
        });
        open
    }
}
fn fields(n: &Node) -> Vec<(&'static str, String)> {
    if let Some(a) = &n.net {
        return vec![
            ("网卡", n.name.clone()),
            ("描述", n.manufacturer.clone()),
            ("MAC", n.hw.clone()),
            ("连接", n.problem.clone()),
            ("索引", a.index.to_string()),
            ("MTU", a.mtu.to_string()),
            ("接收字节", a.bytes[0].to_string()),
            ("发送字节", a.bytes[1].to_string()),
            ("接口", n.id.clone()),
        ];
    }
    let mut f = n.info();
    f.extend([
        ("实例 ID", n.id.clone()),
        ("父设备", n.parent.clone()),
        ("设备对象", n.pdo.clone()),
    ]);
    f
}
impl Tree {
    fn details(&mut self, ui: &mut Ui) -> Option<Node> {
        let mut open = None;
        ui.horizontal(|ui| {
            for (i, s) in ["设备详情", "关联设备", "插拔记录"].iter().enumerate() {
                if ui.selectable_label(self.tab == i, *s).clicked() {
                    self.tab = i
                }
            }
            if let Some(n) = &self.selected {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.live(&n.id).is_some() {
                        if ui.button("配置会话").clicked() {
                            open = Some(n.clone())
                        }
                    } else {
                        ui.colored_label(RED, "已拔出 · 最后快照");
                    }
                    if ui.button("复制详情").clicked() {
                        ui.ctx().copy_text(
                            fields(n)
                                .into_iter()
                                .map(|(k, v)| format!("{k}\t{v}"))
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )
                    }
                    ui.add(Label::new(RichText::new(n.title()).color(BLUE)).truncate());
                });
            }
        });
        ui.separator();
        ScrollArea::vertical()
            .id_salt(("details", self.tab, self.selected.as_ref().map(|n| &n.id)))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.tab == 2 {
                    if self.events.is_empty() {
                        ui.weak("等待设备插拔，保留最近 100 条变化");
                    }
                    for (t, on, n) in &self.events {
                        ui.horizontal(|ui| {
                            ui.monospace(t);
                            ui.colored_label(
                                if *on { TEAL } else { RED },
                                if *on { "插入" } else { "拔出" },
                            );
                            if ui.link(n.title()).clicked() {
                                self.selected = Some(n.clone());
                                self.tab = 0
                            }
                            ui.weak(&n.id);
                        });
                    }
                } else if let Some(n) = self.selected.clone() {
                    if self.tab == 0 {
                        let f = fields(&n)
                            .into_iter()
                            .filter(|(_, v)| !v.is_empty())
                            .collect::<Vec<_>>();
                        ui.columns(2, |cols| {
                            let half = f.len().div_ceil(2);
                            for (i, (key, value)) in f.iter().enumerate() {
                                cols[i / half].horizontal_top(|ui| {
                                    ui.add_sized(
                                        [96., 20.],
                                        Label::new(RichText::new(*key).color(DIM)),
                                    );
                                    ui.add(Label::new(RichText::new(value).color(TEXT)).wrap());
                                });
                            }
                        });
                    } else {
                        let mut found = false;
                        for other in &self.rows {
                            let relation = if n.parent == other.id {
                                "父设备"
                            } else if n.id == other.parent {
                                "子设备"
                            } else if !n.parent.is_empty()
                                && n.parent == other.parent
                                && other.id != n.id
                            {
                                "同级接口"
                            } else {
                                continue;
                            };
                            found = true;
                            if ui
                                .link(format!("{relation}     {}     {}", other.title(), other.id))
                                .clicked()
                            {
                                self.selected = Some(other.clone());
                                self.tab = 0
                            }
                        }
                        if !found {
                            ui.weak("没有关联设备");
                        }
                    }
                } else {
                    ui.weak("单击设备查看详细信息，双击打开会话配置");
                }
            });
        open
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Draft {
    #[serde(default)]
    policy: crate::recording::Policy,
    #[serde(default)]
    decoder: decoder::Decoder,
    #[serde(default)]
    rule: analysis::Rule,
    protocol: serial::Protocol,
    modules: Vec<usize>,
    template: String,
    #[serde(skip)]
    folder: Option<PathBuf>,
    capture_dir: usize,
    capture_q: String,
    #[serde(skip)]
    n: Node,
    cfg: Config,
    view: usize,
    dir: usize,
    q: String,
}
impl Draft {
    fn new(n: Node) -> Self {
        let mode = if n.id == DEMO {
            3
        } else if n.net.is_some() {
            5
        } else if !n.port.is_empty() {
            1
        } else {
            2
        };
        let mut d = Self {
            policy: Default::default(),
            decoder: Default::default(),
            rule: Default::default(),
            protocol: serial::Protocol::raw(),
            modules: vec![0, 1, 2, 3],
            template: "{id}  {dir}  {len} B   {hex}  {text}".into(),
            folder: None,
            capture_dir: 0,
            capture_q: String::new(),
            n,
            cfg: Config {
                mode,
                ..Default::default()
            },
            view: 0,
            dir: 0,
            q: String::new(),
        };
        d.sync();
        d
    }
    fn sync(&mut self) {
        self.cfg.name = match self.cfg.mode {
            0 => self.n.port.clone(),
            1 | 2 => self.n.channel.clone(),
            _ => self.n.id.clone(),
        };
    }
    fn valid(&self, tree: &Tree) -> bool {
        let mode = self.cfg.mode;
        mode == 3
            || tree.live(&self.n.id).is_some_and(|n| match mode {
                0 => {
                    !n.port.is_empty()
                        && n.port == self.cfg.name
                        && self.cfg.baud.parse::<u32>().unwrap_or(0) > 0
                }
                1 | 2 => !n.channel.is_empty() && n.channel == self.cfg.name && n.tap() == mode,
                _ => n.net.is_some(),
            })
    }
    fn configure(&mut self, ctx: &Context, tree: &Tree) -> (bool, bool) {
        if let Some(n) = tree.live(&self.n.id)
            && (n.channel != self.n.channel
                || n.port != self.n.port
                || n.stack != self.n.stack
                || n.mapping != self.n.mapping)
        {
            self.n = n.clone();
        }
        let (mut cancel, mut start) = (false, false);
        let m = dialog("config").show(ctx, |ui| {
            ui.set_width(753.);
            ui.spacing_mut().item_spacing = vec2(7., 6.);
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().button_padding = vec2(7., 4.);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if self.cfg.mode == 0 {
                        "串口调试助手"
                    } else {
                        "会话配置"
                    })
                    .size(20.)
                    .strong()
                    .color(TEXT),
                );
                ui.weak(if self.cfg.mode == 0 {
                    "设置连接参数，进入助手后可单独配置协议"
                } else {
                    "每个设备独立采集，各视图共享数据"
                });
            });
            ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() - 164.).max(290.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("数据源");
                        let mut pick = None;
                        ComboBox::from_id_salt("source")
                            .selected_text(self.n.title())
                            .width(620.)
                            .truncate()
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(self.n.id == DEMO, "演示数据").clicked()
                                {
                                    pick = Some(demo_source())
                                }
                                for n in &tree.rows {
                                    if !tree.removed(&n.id)
                                        && ui
                                            .selectable_label(
                                                n.id == self.n.id,
                                                format!(
                                                    "{}   {}   {}",
                                                    n.title(),
                                                    n.ids(),
                                                    n.channel
                                                ),
                                            )
                                            .on_hover_text(&n.id)
                                            .clicked()
                                    {
                                        pick = Some(n.clone())
                                    }
                                }
                            });
                        if let Some(node) = pick {
                            let other = Self::new(node);
                            let direct = self.cfg.mode == 0 && !other.n.port.is_empty();
                            self.n = other.n;
                            if !direct {
                                self.cfg = other.cfg;
                            }
                        }
                    });
                    ui.add(Label::new(RichText::new(&self.n.id).color(DIM).small()).truncate());
                    if self.n.net.is_some() {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.cfg.mode, 5, "流量统计");
                            ui.selectable_value(&mut self.cfg.mode, 4, "以太网帧 · Npcap");
                        });
                        ui.weak(if self.cfg.mode == 4 {
                            "需本机安装 Npcap，非混杂模式。依据源 MAC 判断收发。"
                        } else {
                            "按网卡计数器计算收发速率，无需抓包驱动。"
                        });
                    } else if !self.n.port.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.cfg.mode, 1, "串口监控");
                            ui.selectable_value(&mut self.cfg.mode, 0, "串口调试助手（独占）");
                        });
                        if self.cfg.mode == 0 {
                            ui.label("主动打开串口收发数据，请先关闭占用该端口的程序。");
                            serial::settings(ui, &mut self.cfg);
                        } else {
                            ui.label("观察其他程序的收发数据，不独占串口。");
                        }
                    } else if self.cfg.mode == 2 {
                        ui.label("USB 监控");
                    }
                    self.sync();
                    if matches!(self.cfg.mode, 1 | 2) {
                        if self.cfg.name.is_empty() {
                            if self.n.tap() != 0 {
                                ui.colored_label(RED, &self.n.mapping);
                            } else if let Some(rule) = self.n.coverage(self.cfg.mode) {
                                ui.colored_label(
                            RED,
                            format!(
                                "匹配 {rule}，尚未挂载。请确认已升级监控驱动，重新连接后刷新。"
                            ),
                        );
                            } else if tree.rows.iter().any(|n| n.parent == self.n.id) {
                                ui.colored_label(
                                    DIM,
                                    "请展开此设备，双击具体的串口或 USB 调试接口。",
                                );
                            } else {
                                ui.colored_label(
                                    RED,
                                    "当前监控驱动包未匹配此接口的硬件 ID 或兼容 ID。",
                                );
                            }
                        } else {
                            ui.colored_label(
                                TEAL,
                                format!("{}   ·   {}", self.cfg.name, self.n.status()),
                            );
                        }
                    }
                    if !matches!(self.cfg.mode, 0 | 5) {
                        self.processing(ui)
                    }
                });
            ui.separator();
            let blocked = access_issue(&self.cfg);
            if let Some(message) = &blocked {
                ui.colored_label(RED, message);
            }
            ui.horizontal(|ui| {
                cancel = action(ui, "取消", false);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = if self.cfg.mode == 0 {
                        true
                    } else {
                        self.ready()
                    };
                    if !ready && self.cfg.mode != 0 {
                        ui.colored_label(RED, "请至少选择一个视图，并为导出模块指定文件夹");
                    }
                    ui.add_enabled_ui(blocked.is_none() && self.valid(tree) && ready, |ui| {
                        start = action(
                            ui,
                            if self.cfg.mode == 0 {
                                "连接串口"
                            } else {
                                "开始监控"
                            },
                            true,
                        );
                    });
                });
            });
        });
        (cancel || m.should_close(), start)
    }
}
struct Pane {
    line_indexes: [crate::dialogs::LineIndex; 3],
    traffic: Traffic,
    lab: laboratory::Lab,
    trigger: playback::Trigger,
    replay: playback::Replay,
    generation: u64,
    frames: analysis::Frames,
    parsed: analysis::Parsed,
    edit_rule: Option<analysis::Rule>,
    offset: usize,
    word: usize,
    assistant: serial::Assistant,
    id: u64,
    d: Draft,
    stream: StreamView,
    worker: Option<Session>,
    recorder: Option<Recorder>,
    record_stats: Option<std::sync::Arc<crate::recording::Stats>>,
    formats: [bool; 3],
    display_dropped: u64,
    running: bool,
    error: String,
    rows: VecDeque<Packet>,
    shown: VecDeque<u64>,
    bytes: usize,
    total: u64,
    counts: [u64; 2],
    lost: u64,
    rates: VecDeque<[f32; 2]>,
    inspect: Option<Packet>,
    reference: Option<Packet>,
    record: Option<String>,
    selected: Option<u64>,
    split: bool,
    delta: bool,
    reconnect: bool,
    waiting: bool,
    fmt: usize,
    follow: bool,
}
impl Pane {
    fn new(id: u64, d: Draft) -> Self {
        Self {
            traffic: Default::default(),
            line_indexes: Default::default(),
            lab: Default::default(),
            id,
            frames: Default::default(),
            parsed: d.rule.parse().unwrap_or_default(),
            edit_rule: None,
            offset: 0,
            word: 4,
            d,
            trigger: Default::default(),
            replay: Default::default(),
            generation: 0,
            assistant: Default::default(),
            stream: Default::default(),
            recorder: None,
            record_stats: None,
            formats: [true, false, false],
            display_dropped: 0,
            worker: None,
            running: false,
            error: String::new(),
            rows: Default::default(),
            shown: Default::default(),
            bytes: 0,
            total: 0,
            counts: [0; 2],
            lost: 0,
            rates: Default::default(),
            inspect: None,
            reference: None,
            record: None,
            selected: None,
            split: false,
            delta: false,
            reconnect: true,
            waiting: false,
            fmt: 0,
            follow: true,
        }
    }
    fn start(&mut self, tree: &Tree) {
        self.waiting = false;
        if self.lab.offline {
            self.start_simulator();
            return;
        }
        if !self.refresh_target(tree) || !self.d.valid(tree) {
            self.error = "设备已断开或监控通道已变化，请重新配置".into();
            return;
        }
        if let Some(message) = access_issue(&self.d.cfg) {
            self.error = message;
            return;
        }
        match Recorder::create(&self.d, self.id) {
            Ok(rec) => {
                self.record_stats = rec.as_ref().map(|r| r.stats.clone());
                self.recorder = rec;
            }
            Err(e) => {
                self.error = format!("创建录制文件失败 {e}");
                return;
            }
        }
        self.running = true;
        self.error.clear();
        if self.d.cfg.mode == 5 {
            self.d.n = tree.live(&self.d.n.id).unwrap().clone()
        } else {
            self.worker = Some(Session::attach(
                self.d.cfg.clone(),
                self.d.capture_dir,
                self.d.capture_q.clone(),
                self.recorder.as_ref().map(Recorder::input),
                self.traffic.clone(),
            ));
        }
    }
    fn stop(&mut self) {
        self.collect_losses();
        self.waiting = false;
        self.replay.playing = false;
        self.running = false;
        self.frames.break_stream();
        self.assistant.halt();
        self.lab.halt();
        self.worker = None;
        self.traffic.pause();
        self.finish_writing();
    }
    fn sample(&mut self, tree: &Tree) {
        if self.waiting && self.refresh_target(tree) && self.d.valid(tree) {
            self.start(tree);
            return;
        }
        if !self.running || self.d.cfg.mode == 3 || self.lab.offline {
            return;
        }
        if !self.d.valid(tree) || !tree.live(&self.d.n.id).is_some_and(|n| self.same_device(n)) {
            self.disconnected();
            self.error = "设备已离线或通道发生变化".into();
            return;
        }
        if self.d.cfg.mode == 5 {
            let next = tree.live(&self.d.n.id).unwrap().net.as_ref().unwrap();
            let prev = self.d.n.net.as_mut().unwrap();
            let secs = next.when.duration_since(prev.when).as_secs_f32().max(0.001);
            let mut rate = [0.; 2];
            for (i, rate) in rate.iter_mut().enumerate() {
                let delta = next.bytes[i].saturating_sub(prev.bytes[i]);
                self.counts[i] += delta;
                *rate = delta as f32 / secs;
            }
            self.rates.push_back(rate);
            if self.rates.len() > 180 {
                self.rates.pop_front();
            }
            *prev = next.clone();
        }
    }
    fn push(&mut self, mut p: Packet, q: &str) {
        if !p.matches(self.d.capture_dir, &self.d.capture_q) {
            self.lost += p.lost as u64;
            return;
        }
        self.total += 1;
        p.id = self.total;
        if self.worker.is_none() {
            self.traffic.observe(&p)
        }
        if self.lab.offline && self.recorder.as_ref().is_some_and(|r| !r.input().send(&p)) {
            self.finish_writing();
        }
        if self.record.is_some() {
            self.display_dropped += p.skipped as u64;
        }
        if self.d.cfg.mode == 0 && self.running {
            self.lab.observe(&p);
        }
        if self.d.cfg.mode == 0 && p.rx {
            self.assistant.parse(&self.d.protocol, &p)
        }
        self.lost += p.lost as u64;
        self.counts[(!p.rx) as usize] += p.len as u64;
        if p.matches(self.d.dir, q) && self.d.rule.accepts(&self.parsed, &p) {
            self.shown.push_back(p.id)
        }
        self.bytes += p.data.len();
        self.rows.push_back(p);
        self.check_trigger();
        while self.rows.len() > MAX || self.bytes > 32 * 1024 * 1024 {
            let old = self.rows.pop_front().unwrap();
            self.bytes -= old.data.len();
            if self.shown.front() == Some(&old.id) {
                self.shown.pop_front();
            }
        }
    }
    fn collect_losses(&mut self) {
        if let Some(w) = &self.worker {
            let (dropped, gaps) = w.take_losses();
            self.display_dropped += dropped;
            self.lost += gaps;
            if dropped > 0 && self.d.cfg.mode == 0 {
                self.assistant.halt();
                self.lab.halt();
                self.error = "界面队列有丢帧，串口自动任务已停止".into();
            }
        }
    }
    fn poll(&mut self) {
        self.collect_losses();
        if self.recorder.as_ref().is_some_and(|r| r.done()) {
            self.finish_writing();
            self.d.modules.retain(|i| *i < views::VISUALS);
        }
        let q = self.d.q.trim().to_ascii_uppercase();
        let begin = Instant::now();
        for _ in 0..512 {
            let Some(w) = &self.worker else { break };
            match w.input.try_recv() {
                Ok(Ok(p)) => self.push(p, &q),
                Ok(Err(e)) => {
                    let opened = w.opened.load(std::sync::atomic::Ordering::Acquire);
                    self.error = format!("{e:#}");
                    if opened {
                        self.disconnected()
                    } else {
                        self.stop()
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                _ => {
                    self.stop();
                    self.error = "采集线程已退出".into();
                    break;
                }
            }
            if begin.elapsed().as_millis() >= 3 {
                break;
            }
        }
        if self.d.cfg.mode == 0 && self.running {
            self.periodic();
            self.poll_lab(&q);
        }
    }
    fn graph(&self, ui: &mut Ui) {
        let last = self.rates.back().copied().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.colored_label(TEAL, format!("RX  {:.1} KiB/s", last[0] / 1024.));
            ui.colored_label(BLUE, format!("TX  {:.1} KiB/s", last[1] / 1024.));
            ui.weak("最近 180 个采样点");
        });
        let (rect, _) =
            ui.allocate_exact_size(ui.available_size().max(vec2(100., 44.)), Sense::hover());
        fill(ui, rect, 5, BG);
        let max = self.rates.iter().flatten().copied().fold(1., f32::max);
        for i in 1..4 {
            let y = rect.top() + rect.height() * i as f32 / 4.;
            ui.painter().hline(rect.x_range(), y, Stroke::new(1., LINE));
        }
        for (k, color) in [TEAL, BLUE].into_iter().enumerate() {
            let points: Vec<_> = self
                .rates
                .iter()
                .rev()
                .enumerate()
                .map(|(i, v)| {
                    pos2(
                        rect.right() - rect.width() * i as f32 / 179.,
                        rect.bottom() - 3. - (rect.height() - 9.) * v[k] / max,
                    )
                })
                .collect();
            if points.len() > 1 {
                ui.painter()
                    .add(Shape::line(points, Stroke::new(1.8, color)));
            }
        }
    }
    fn body(&mut self, ui: &mut Ui, tree: &Tree, layout: &crate::dialogs::LayoutSpec) {
        ui.spacing_mut().button_padding = vec2(7., 4.);
        ui.spacing_mut().interact_size.y = 23.;
        ui.spacing_mut().item_spacing = vec2(5., 4.);
        if self.d.cfg.mode == 0 {
            self.serial_body(ui, tree);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.record.is_some() {
                ui.colored_label(BLUE, "离线");
            } else if ui
                .add(
                    Button::new(
                        RichText::new(if self.waiting {
                            "取消等待"
                        } else if self.running {
                            "停止"
                        } else {
                            "启动"
                        })
                        .color(if self.running { RED } else { TEAL }),
                    )
                    .fill(if self.running { c(0xffebe9) } else { GREEN }),
                )
                .clicked()
            {
                if self.running || self.waiting {
                    self.stop()
                } else {
                    self.start(tree)
                }
            }
            if matches!(self.d.cfg.mode, 1 | 2)
                && ui
                    .checkbox(&mut self.reconnect, "重连")
                    .on_hover_text("设备重新上线时恢复同一接口的监控")
                    .changed()
                && !self.reconnect
            {
                self.waiting = false;
            }
            ui.colored_label(TEAL, format!("RX  {} B", self.counts[0]));
            ui.colored_label(BLUE, format!("TX  {} B", self.counts[1]));
            if self.d.cfg.mode != 5 {
                ui.weak(format!("{} 条", self.total));
            }
            if let Some(n) = self
                .worker
                .as_ref()
                .map(Session::readers)
                .filter(|&n| n > 1)
            {
                ui.colored_label(TEAL, format!("共享 {n}"))
                    .on_hover_text("多个监控会话共用同一采集源，显示筛选和录制分别处理");
            }
            if self.lost != 0 || self.display_dropped != 0 {
                ui.colored_label(
                    RED,
                    format!("驱动缺口 {} · 显示丢帧 {}", self.lost, self.display_dropped),
                )
                .on_hover_text("显示队列溢出不会中断单独的录制队列");
            }
            self.recording_menu(ui);
            self.trigger_button(ui);
            if self.record.is_none() && ui.button("清空").clicked() {
                self.clear_data();
            }
        });
        if self.record.is_some() {
            self.replay_bar(ui);
        }
        if !self.error.is_empty() {
            ui.colored_label(RED, &self.error);
        }
        if self.waiting {
            ui.colored_label(DIM, "正在等待原设备的监控通道恢复");
        }
        if self.d.cfg.mode == 5 {
            self.graph(ui);
            return;
        }
        let label = self.rule_label();
        let framed = self.d.rule.mode != 0;
        let mut building = false;
        let (rows, shown) = if framed {
            self.frames.update(
                &self.rows,
                &self.d,
                &self.parsed,
                if self.record.is_some() {
                    self.replay.capture_clock()
                } else {
                    self.running.then(chrono::Local::now)
                },
                ui.ctx(),
            );
            building = self.frames.pending(&self.rows);
            (&self.frames.rows, &mut self.frames.shown)
        } else {
            (&self.rows, &mut self.shown)
        };
        let mut changed = false;
        let base = rows.front().map_or(0, |p| p.id);
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("view")
                .width(126.)
                .truncate()
                .selected_text(VIEWS[self.d.view])
                .show_ui(ui, |ui| {
                    for &v in &self.d.modules {
                        if v < views::VISUALS {
                            ui.selectable_value(&mut self.d.view, v, VIEWS[v]);
                        }
                    }
                });
            if self.d.view == 0 && ui.selectable_label(self.split, "分栏").clicked() {
                self.split = true;
                self.d.dir = 0;
                changed = true;
            }
            for (i, v) in ["合并", "RX", "TX"].iter().enumerate() {
                if ui
                    .selectable_label(self.d.dir == i && !(self.d.view == 0 && self.split), *v)
                    .clicked()
                {
                    self.split = false;
                    self.d.dir = i;
                    changed = true;
                }
            }
            changed |= ui
                .add(
                    TextEdit::singleline(&mut self.d.q)
                        .hint_text("筛选")
                        .desired_width(if ui.max_rect().width() < 360. {
                            54.
                        } else {
                            85.
                        }),
                )
                .changed();
            ui.checkbox(&mut self.follow, "跟随");
            if matches!(self.d.view, 0..=2 | 4 | 5 | 10..=12) {
                ui.checkbox(&mut self.delta, "Δt")
                    .on_hover_text("与上一条可见报文的时间差（毫秒）");
            }
            if changed {
                let q = self.d.q.trim().to_ascii_uppercase();
                *shown = rows
                    .iter()
                    .filter(|p| p.matches(self.d.dir, &q) && self.d.rule.accepts(&self.parsed, p))
                    .map(|p| p.id)
                    .collect();
            }
            if ui
                .selectable_label(framed || self.d.rule.filters(), label)
                .clicked()
            {
                self.edit_rule = Some(self.d.rule.clone());
            }
            if framed {
                ui.weak(format!("{} 帧", shown.len()));
                if self.frames.dropped > 0 {
                    ui.colored_label(RED, format!("丢弃 {} 段", self.frames.dropped));
                }
            }
            if building {
                ui.weak("组帧中…");
                return;
            }
            ui.menu_button("导出", |ui| {
                ui.weak(format!("当前筛选  {} 条", shown.len()));
                for (i, f) in FORMATS.iter().enumerate() {
                    if ui.button(f.0).clicked() {
                        self.fmt = i;
                        ui.close_menu();
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name(format!("TraceDesk-{}.{}", self.id, f.1))
                            .save_file()
                            && let Err(e) = save(
                                &path,
                                self.fmt,
                                shown.iter().map(|x| &rows[(x - base) as usize]),
                            )
                        {
                            self.error = e.to_string()
                        }
                    }
                }
            });
        });
        ui.separator();
        if changed {
            self.line_indexes = Default::default();
            self.stream = Default::default()
        }
        if matches!(self.d.view, 6..=9) {
            self.stream_view(ui, changed, base);
            return;
        }
        if self.d.view == 0 {
            let mut lane = crate::dialogs::Lane {
                indexes: &mut self.line_indexes,
                layout,
                rows,
                shown,
                base,
                split: self.split,
                follow: &mut self.follow,
                inspect: &mut self.inspect,
                selected: &mut self.selected,
                delta: self.delta,
            };
            let rect = ui.available_rect_before_wrap();
            if rect.height() < 32. {
                return;
            }
            if self.split {
                let mut a = rect;
                let mut b = rect;
                a.max.x = rect.center().x - 1.;
                b.min.x = rect.center().x + 1.;
                lane.lane(ui, a, 1);
                lane.lane(ui, b, 2);
            } else {
                lane.lane(ui, rect, self.d.dir);
            }
            return;
        }
        if self.d.view == 10 {
            ui.add(TextEdit::singleline(&mut self.d.template).desired_width(f32::INFINITY));
        }
        if self.d.view == 12 {
            self.d.decoder.controls(ui, false);
        }
        if self.d.view == 3 {
            let stats = self.traffic.snapshot(self.running.then(chrono::Local::now));
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.colored_label(
                        TEXT,
                        format!(
                            "累计 {} 条    保留 {} 条    筛选后 {} 条",
                            stats.packets.iter().sum::<u64>(),
                            rows.len(),
                            shown.len()
                        ),
                    );
                    let sum = (stats.bytes[0] as f64 + stats.bytes[1] as f64).max(1.);
                    let rates = stats.rate();
                    for (i, v) in stats.bytes.iter().enumerate() {
                        let share = *v as f64 / sum;
                        let color = [TEAL, BLUE][i];
                        ui.add_space(5.);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(["接收 RX", "发送 TX"][i])
                                    .size(14.)
                                    .color(color)
                                    .strong(),
                            );
                            ui.label(
                                RichText::new(format!("{v} B"))
                                    .monospace()
                                    .size(15.)
                                    .color(TEXT)
                                    .strong(),
                            );
                            ui.label(
                                RichText::new(format!("{:.1}%", share * 100.))
                                    .size(14.)
                                    .color(TEXT),
                            );
                        });
                        let (track, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 8.), Sense::hover());
                        fill(ui, track, 4, c(0xe6ecf4));
                        if *v > 0 {
                            let mut bar = track;
                            bar.set_width(track.width() * share as f32);
                            fill(ui, bar, 4, color);
                        }
                        let avg = *v as f64 / stats.packets[i].max(1) as f64;
                        ui.colored_label(
                            DIM,
                            format!(
                                "{} 条    均长 {avg:.1} B    最长 {} B",
                                stats.packets[i], stats.max_len[i]
                            ),
                        );
                        ui.colored_label(
                            TEXT,
                            format!("最近一秒 {} B/s    峰值 {} B/s", rates[i], stats.peaks[i]),
                        );
                    }
                    ui.add_space(5.);
                    let pairs = stats.delays.iter().sum::<u64>();
                    if pairs > 0 {
                        ui.separator();
                        ui.strong(format!(
                            "响应间隔    {} 组    平均 {:.2} ms",
                            pairs,
                            stats.delay_us as f64 / pairs as f64 / 1000.
                        ));
                        for (i, label) in [
                            "< 1 ms",
                            "1–5 ms",
                            "5–20 ms",
                            "20–100 ms",
                            "100–500 ms",
                            "≥ 500 ms",
                        ]
                        .iter()
                        .enumerate()
                        {
                            ui.horizontal(|ui| {
                                ui.add_sized([96., 18.], Label::new(*label));
                                let w = (ui.available_width() - 86.).max(14.);
                                let (track, _) =
                                    ui.allocate_exact_size(vec2(w, 7.), Sense::hover());
                                fill(ui, track, 3, BG);
                                let n = stats.delays[i];
                                if n > 0 {
                                    let mut bar = track;
                                    bar.set_width(w * n as f32 / pairs as f32);
                                    fill(ui, bar, 3, BLUE);
                                }
                                ui.label(n.to_string());
                            });
                        }
                        ui.colored_label(DIM, "按同一来源最近一次 TX 到首条 RX 估算。");
                    }
                    ui.colored_label(
                        DIM,
                        "累计值基于采集筛选后的原始报文，独立于显示筛选与组帧。",
                    );
                });
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let width = ui.available_width();
        ScrollArea::both()
            .auto_shrink([false, false])
            .stick_to_bottom(self.follow)
            .show_rows(ui, 24., shown.len(), |ui, range| {
                for i in range {
                    let p = &rows[(shown[i] - base) as usize];
                    let body = if self.d.view == 12 {
                        self.d.decoder.summary(&p.data)
                    } else {
                        views::render(
                            self.d.view,
                            p,
                            i.checked_sub(1).map(|k| &rows[(shown[k] - base) as usize]),
                            &self.d.template,
                        )
                    };
                    let body = if self.delta {
                        let dt = i
                            .checked_sub(1)
                            .map(|k| compare::elapsed(&rows[(shown[k] - base) as usize], p))
                            .unwrap_or_else(|| "—".into());
                        format!("{dt:>12}   {body}")
                    } else {
                        body
                    };
                    let (rect, res) = ui.allocate_exact_size(
                        vec2(width.max(155. + body.chars().count() as f32 * 8.), 24.),
                        Sense::click(),
                    );
                    if self.d.dir == 0 {
                        fill(
                            ui,
                            rect,
                            0,
                            merged_row(p.rx, i % 2 == 1, res.hovered(), false),
                        )
                    } else if res.hovered() || i % 2 == 0 {
                        fill(ui, rect, 2, if res.hovered() { ICE } else { c(0xf5f8fc) })
                    }
                    let x = rect.left() + 4.;
                    let y = rect.center().y;
                    mono(ui, x, y, p.time.format("%H:%M:%S%.3f"), 13., DIM);
                    mono(
                        ui,
                        x + 100.,
                        y,
                        if p.rx { "RX" } else { "TX" },
                        13.,
                        if p.rx { TEAL } else { BLUE },
                    );
                    mono(ui, x + 128., y, body, 13., TEXT);
                    if res.double_clicked() {
                        self.d.decoder.inspect = self.d.view == 12;
                        self.inspect = Some(p.clone())
                    }
                    res.on_hover_text("双击查看全部字节");
                }
            });
    }
}

fn demo_source() -> Node {
    Node {
        id: DEMO.into(),
        name: "演示数据".into(),
        ..Default::default()
    }
}
pub struct Studio {
    history: history::History,
    diagnostics: Option<diagnostics::Diagnostics>,
    timeline: timeline::Timeline,
    logo: TextureHandle,
    desk: Dialogs,
    tree: Tree,
    panes: Vec<Pane>,
    draft: Option<Draft>,
    next: u64,
    layout: layout::LayoutState,
    rx: mpsc::Receiver<Result<Vec<Node>, String>>,
    refresh: mpsc::Sender<()>,
    notice: String,
    details: bool,
    workspace: workspace::Tools,
    side: bool,
}
impl Studio {
    pub fn new(ctx: &Context, preview: Option<PathBuf>) -> Self {
        let args = |s: &str| std::env::args_os().any(|a| a == s);
        let desk = Dialogs::new(ctx, preview.clone());

        let (tx, rx) = mpsc::sync_channel(1);
        let (refresh, trigger) = mpsc::channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let mut cache = inventory::DeviceCache::default();
            let mut force = true;
            loop {
                let result = cache.read(force).and_then(|mut rows| {
                    rows.extend(net::adapters().map_err(|e| e.to_string())?);
                    Ok(rows)
                });
                if tx.send(result).is_err() {
                    break;
                }
                wake.request_repaint();
                force = match trigger.recv_timeout(Duration::from_millis(650)) {
                    Ok(_) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(_) => break,
                };
            }
        });
        let img = crate::app_icon();
        let logo = ctx.load_texture(
            "TraceDesk",
            ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.rgba,
            ),
            TextureOptions::LINEAR,
        );
        let mut app = Self {
            history: Default::default(),
            logo,
            desk,
            tree: Tree::default(),
            panes: vec![],
            draft: None,
            next: 0,
            layout: Default::default(),
            rx,
            refresh,
            notice: String::new(),
            details: true,
            diagnostics: None,
            timeline: Default::default(),
            workspace: Default::default(),
            side: true,
        };
        if preview.is_some() {
            if let Ok(Ok(nodes)) = app.rx.recv_timeout(Duration::from_secs(3)) {
                app.tree.update(nodes, Instant::now());
                app.tree.selected = app
                    .tree
                    .rows
                    .iter()
                    .find(|n| n.id.starts_with("USB\\VID"))
                    .cloned();
            }
            if args("--hotplug") {
                let mut nodes = vec![];
                for (i, name) in ["演示 · USB 调试接口", "演示 · USB 串口"]
                    .into_iter()
                    .enumerate()
                {
                    let n = Node {
                        id: format!("USB\\DEMO{i}"),
                        name: name.into(),
                        ..Default::default()
                    };
                    app.tree
                        .recent
                        .insert(n.id.clone(), (Instant::now(), i == 0));
                    nodes.push(n);
                }
                nodes.append(&mut app.tree.rows);
                app.tree.rows = nodes;
            }
            if !args("--idle") {
                for i in 1..=2 {
                    let mut p = Pane::new(i, Draft::new(demo_source()));
                    for j in 0..30 {
                        let mut packet = demo(j);
                        packet.time -= chrono::Duration::milliseconds((29 - j) as i64 * 310);
                        p.push(packet, "")
                    }
                    p.d.view = if args("--stats") && i == 1 {
                        3
                    } else {
                        (i - 1) as usize
                    };
                    app.panes.push(p)
                }
                app.next = 2;
            }
            if args("--pair-demo") {
                for (a, b) in [(14, 13), (13, 14), (12, 11), (11, 12)] {
                    app.tree.rows.insert(
                        0,
                        Node {
                            id: format!("DEMO/{a}"),
                            name: "TraceDesk 虚拟串口（演示）".into(),
                            port: format!("COM{a}"),
                            peer: format!("COM{b}"),
                            service: "TracePair".into(),
                            stack: "TracePair".into(),
                            mapping: "串口号 · 模拟数据".into(),
                            channel: format!("TracePairTap{a}"),
                            ..Default::default()
                        },
                    );
                }
                app.tree.selected = app.tree.rows.first().cloned();
                app.desk.preview_pairs();
            }
            if args("--connect") {
                app.panes.clear();
                let Some(port) = app.tree.rows.iter().find(|n| !n.port.is_empty()).cloned() else {
                    return app;
                };
                let mut d = Draft::new(port);
                d.cfg.mode = 0;
                d.sync();
                app.draft = Some(d);
            }
            if args("--serial") {
                app.panes.clear();
                app.next = 0;
                self::serial::preview(&mut app, args("--settings"));
            }
            if args("--diagnostics") {
                app.show_diagnostics();
            }
            if args("--history") {
                app.history.preview();
            }
            if args("--lab") {
                app.panes.clear();
                app.open_lab();
                app.panes[0].lab.preview(args);
            }
            if args("--workspace") {
                app.workspace.open = true;
            }
            if args("--timeline") {
                app.timeline.open = true;
            }
            if args("--trigger") && !app.panes.is_empty() {
                app.panes[0].trigger.open = true;
            }
            if args("--replay") && !app.panes.is_empty() {
                let data = app.panes[0].rows.iter().cloned().collect();
                app.panes[0].load_record("演示记录.jsonl".into(), data);
            }
            if args("--rules") && !app.panes.is_empty() {
                app.panes[0].edit_rule = Some(Default::default());
            }
            if args("--compare") && !app.panes.is_empty() {
                let p = &mut app.panes[0];
                p.delta = true;
                p.reference = p.rows.get(1).cloned();
                p.inspect = p.rows.back().cloned();
            }
            if args("--config") {
                let mut d = Draft::new(demo_source());
                if args("--all") {
                    d.modules = (0..views::VISUALS).collect()
                }
                app.draft = Some(d)
            }
            if args("--decoder") && !app.panes.is_empty() {
                let p = &mut app.panes[0];
                p.d.decoder.inspect = true;
                let mut data = Packet::new(
                    "Demo",
                    true,
                    vec![0, 1, 0, 0, 0, 7, 1, 3, 4, 0, 250, 0, 130],
                );
                data.id = 1;
                p.inspect = Some(data);
            }
        }
        app
    }
    fn draw(&mut self, ctx: &Context) {
        let now = Instant::now();
        self.tree.expire(now);
        if let Ok(scan) = self.rx.try_recv() {
            match scan {
                Ok(rows) => {
                    if self.notice != "请先选择左侧设备" {
                        self.notice.clear();
                    }
                    self.tree.update(rows, now);
                    if self.diagnostics.as_ref().is_some_and(|d| d.refreshing) {
                        self.show_diagnostics();
                    }
                    for pane in &mut self.panes {
                        pane.sample(&self.tree)
                    }
                }
                Err(e) => self.notice = e,
            }
        }
        for pane in &mut self.panes {
            if pane.replay.playing {
                pane.tick(now);
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            if pane.worker.is_some() || (pane.lab.offline && pane.running) {
                pane.poll();
                ctx.request_repaint_after(Duration::from_millis(if pane.lab.busy() {
                    5
                } else if pane.d.cfg.mode == 0 {
                    self.desk.layout.refresh_ms.min(33)
                } else {
                    self.desk.layout.refresh_ms
                }))
            }
        }
        self.desk.layout_dialog(ctx);
        if !self.desk.notice.is_empty() {
            self.notice = std::mem::take(&mut self.desk.notice);
        }
        if ctx.style().visuals.widgets.inactive.bg_fill != c(0xf0f4fb) {
            let mut st = (*ctx.style()).clone();
            st.visuals.widgets.inactive.bg_fill = c(0xf0f4fb);
            st.visuals.widgets.inactive.weak_bg_fill = c(0xe8eef8);
            st.visuals.widgets.inactive.fg_stroke.color = TEXT;
            st.visuals.widgets.inactive.bg_stroke = Stroke::new(1., LINE);
            st.visuals.widgets.inactive.corner_radius = 5.into();
            st.visuals.widgets.hovered.weak_bg_fill = c(0xdce7ff);
            st.visuals.widgets.hovered.bg_fill = ICE;
            st.visuals.widgets.hovered.fg_stroke.color = BLUE;
            st.visuals.selection.bg_fill = c(0xcddfff);
            st.visuals.selection.stroke = Stroke::new(1., BLUE);
            st.visuals.faint_bg_color = BG;
            st.visuals.window_fill = WHITE;
            st.visuals.window_stroke = Stroke::new(1., LINE);
            st.visuals.window_corner_radius = 9.into();
            st.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
            st.visuals.widgets.noninteractive.fg_stroke.color = TEXT;
            st.spacing.button_padding = vec2(9., 5.);
            ctx.set_style(st);
        }
        if self
            .tree
            .recent
            .values()
            .any(|(t, _)| t.elapsed().as_secs() >= 3)
        {
            ctx.request_repaint_after(Duration::from_millis(33))
        }
        let mut open = None;
        let mut show_wave_demo = false;
        self.navigation(ctx, &mut open, &mut show_wave_demo);
        if self.details {
            TopBottomPanel::bottom("info")
                .resizable(true)
                .default_height(159.)
                .height_range(85.0..=ctx.screen_rect().height() * 0.45)
                .frame(
                    Frame::new()
                        .fill(WHITE)
                        .inner_margin(Margin::symmetric(15, 7)),
                )
                .show(ctx, |ui| {
                    // Keep the bottom edge anchored even when a tab has little content.
                    ui.set_min_height(ui.available_height());
                    let grip = ui.max_rect().center_top() - vec2(0., 5.);
                    fill(
                        ui,
                        Rect::from_center_size(grip, vec2(44., 3.)),
                        2,
                        c(0xa7b9d2),
                    );
                    open = self.tree.details(ui);
                });
        }
        if self.side {
            SidePanel::left("tree")
                .default_width(305.)
                .width_range(232.0..=ctx.screen_rect().width() * 0.44)
                .resizable(true)
                .frame(Frame::new().fill(WHITE).inner_margin(10))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = vec2(4., 7.);
                    let active: HashSet<String> = self
                        .panes
                        .iter()
                        .filter(|p| p.running && !p.lab.offline)
                        .map(|p| p.d.n.id.clone())
                        .collect();
                    if let Some(n) = self.tree.panel(ui, &active) {
                        open = Some(n)
                    }
                });
        }
        let mut area = Rect::NOTHING;
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(9))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if !self.notice.is_empty() {
                        ui.colored_label(RED, &self.notice);
                    } else if self.panes.is_empty() {
                        ui.weak("双击左侧设备进行配置");
                    } else {
                        ScrollArea::horizontal().id_salt("switch").show(ui, |ui| {
                            for p in &self.panes {
                                if ui
                                    .button(format!(
                                        "{}  {}",
                                        p.id,
                                        p.record
                                            .clone()
                                            .unwrap_or_else(|| p.d.n.title())
                                            .chars()
                                            .take(14)
                                            .collect::<String>()
                                    ))
                                    .clicked()
                                {
                                    if self.layout.zoom.is_some() {
                                        self.layout.zoom = Some(p.id)
                                    }
                                    ctx.move_to_top(LayerId::new(
                                        Order::Middle,
                                        Id::new(("monitor", p.id)),
                                    ));
                                }
                            }
                        });
                    }
                });
                ui.add_space(5.);
                area = ui.available_rect_before_wrap();
                self.layout.arrange(ui, area, &self.panes);
                if self.panes.is_empty() {
                    let mid = area.center();
                    let x = mid.x;
                    let y = mid.y;
                    let card = r(x - 226., y - 110., 452., 220.);
                    fill(ui, card, 15, WHITE);
                    border(ui, card, 15, LINE);
                    for (i, k) in [2, 0, 1].into_iter().enumerate() {
                        let cx = x + 63. * (i as f32 - 1.);
                        fill(
                            ui,
                            r(cx - 21., y - 78., 42., 42.),
                            11,
                            if i == 1 { GREEN } else { ICE },
                        );
                        icon(ui, cx, y - 57., k, if i == 1 { TEAL } else { BLUE });
                    }
                    center(
                        ui,
                        r(x - 210., y - 22., 420., 32.),
                        "多设备监控工作区",
                        21.,
                        TEXT,
                    );
                    center(
                        ui,
                        r(x - 210., y + 15., 420., 25.),
                        "双击设备创建会话，拖动标题栏或边缘调整布局",
                        14.,
                        DIM,
                    );
                    if btn(
                        ui,
                        r(x - 82., y + 54., 164., 34.),
                        "demo",
                        "打开演示配置",
                        ICE,
                        BLUE,
                        3,
                    ) {
                        open = Some(demo_source())
                    }
                }
            });
        if show_wave_demo {
            serial::preview(self, false);
            ctx.request_repaint();
            return;
        }
        if let Some(n) = open {
            self.notice.clear();
            self.draft = Some(Draft::new(n))
        }
        self.panes.retain_mut(|p| {
            let kind = if p.record.is_some() {
                "记录"
            } else if p.lab.offline {
                "虚拟设备"
            } else {
                match p.d.cfg.mode {
                    0 => "串口调试助手",
                    4 => "以太网帧",
                    5 => "网卡统计",
                    k => MODES[k],
                }
            };
            let title = format!(
                "{}   {}   ·   {}",
                p.id,
                kind,
                if let Some(file) = &p.record {
                    file.clone()
                } else if p.d.cfg.mode == 3 {
                    "模拟信号".into()
                } else if !p.d.n.port.is_empty() {
                    p.d.n.port.clone()
                } else {
                    p.d.n.title().chars().take(20).collect::<String>()
                }
            );
            let visible = self
                .layout
                .pane(ctx, area, p, &self.tree, title, &self.desk.layout);
            if p.d.cfg.mode == 0 {
                p.serial_dialog(ctx);
                p.lab_window(ctx);
            }
            p.trigger_dialog(ctx);
            p.analysis_dialog(ctx);
            p.compare_dialog(ctx);
            visible
        });
        self.timeline_window(ctx);
        self.history_window(ctx);
        self.diagnostic_dialog(ctx);
        self.workspace_dialog(ctx);
        if self.desk.pair_dialog(ctx) {
            let _ = self.refresh.send(());
            self.tree.filter = 2;
            self.tree.only_active = false;
            self.tree.search.clear();
            self.tree.fold.remove("串口");
            self.side = true;
        }
        if let Some(d) = &mut self.draft {
            let (cancel, start) = d.configure(ctx, &self.tree);
            if start {
                self.next += 1;
                let mut draft = self.draft.take().unwrap();
                draft.capture_q = draft.capture_q.trim().to_ascii_uppercase();
                if draft.cfg.mode == 0 {
                    draft.modules = vec![0];
                    draft.capture_q.clear();
                    draft.capture_dir = 0;
                    draft.view = 0;
                }
                let mut p = Pane::new(self.next, draft);
                p.start(&self.tree);
                self.panes.push(p);
                self.layout.zoom = None;
            } else if cancel {
                self.draft = None
            }
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.draw(ctx);
        self.desk.screenshot(ctx);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn node(id: &str) -> Node {
        Node {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        }
    }
    #[test]
    fn unplug_reconnect() {
        let mut t = Tree::default();
        let now = Instant::now();
        t.update(vec![node("a")], now);
        assert!(t.recent.is_empty());
        t.update(vec![node("a"), node("b")], now);
        assert!(t.recent["b"].1);
        t.selected = Some(node("a"));
        t.update(vec![node("b")], now);
        assert!(t.removed("a"));
        assert_eq!(t.rows.len(), 2);
        t.update(vec![node("b"), node("a")], now);
        assert!(!t.removed("a"));
        assert_eq!(t.rows.len(), 2);
        t.update(vec![node("b")], now);
        t.expire(now + Duration::from_secs(5));
        assert_eq!(t.rows.len(), 1);
        assert_eq!(t.selected.unwrap().id, "a");
        assert_eq!([fade(1.), fade(3.), fade(4.), fade(5.)], [1., 1., 0.5, 0.]);
    }
    #[test]
    fn stats_deltas_and_reset() {
        let mut n = node("test-adapter");
        let time = Instant::now();
        n.net = Some(net::Adapter {
            when: time,
            bytes: [10, 12],
            mac: vec![],
            mtu: 1500,
            index: 1,
        });
        let mut t = Tree::default();
        t.update(vec![n.clone()], time);
        let mut p = Pane::new(1, Draft::new(n.clone()));
        p.start(&t);
        let update = |n: &mut Node, p: &mut Pane, t: &mut Tree, bytes, seconds| {
            let a = n.net.as_mut().unwrap();
            a.when = time + Duration::from_secs(seconds);
            a.bytes = bytes;
            t.update(vec![n.clone()], time);
            p.sample(t);
        };
        update(&mut n, &mut p, &mut t, [110, 212], 2);
        assert_eq!(p.rates[0], [50., 100.]);
        update(&mut n, &mut p, &mut t, [1, 1], 3);
        assert_eq!(p.counts, [100, 200]);
        t.update(vec![], time);
        p.sample(&t);
        assert!(!p.running);
    }
    #[test]
    fn coverage_is_exact() {
        let mut n = node("test");
        n.compatible = r"USB\Class_02&SubClass_02&Prot_01 > USB\Class_02&SubClass_02".into();
        assert!(n.coverage(1).is_none());
        n.compatible = r"FTDIBUS\COMPORT&VID_0403&PID_6001".into();
        assert!(n.coverage(1).is_some());
        assert!(n.coverage(2).is_none());
        n.compatible = r"USB\ms_comp_winusb".into();
        assert!(n.coverage(2).is_some());
        n.compatible = r"USB\Class_03".into();
        assert!(n.coverage(2).is_none());
        n.ids_all = r"USB\VID_1A86&PID_7523&MI_04".into();
        assert!(n.coverage(1).is_none());
        n.ids_all = r"USB\VID_1A86&PID_7523".into();
        assert!(n.coverage(1).is_some());
    }
    #[test]
    fn device_clicks() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        studio.rx = mpsc::channel().1;
        let mut n = node("COM7");
        n.port = n.id.clone();
        let mut n2 = node("COM8");
        n2.port = n2.id.clone();
        studio.tree.update(vec![n, n2], Instant::now());
        let frame = |s: &mut Studio, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(r(0., 0., 1280., 828.)),
                    events,
                    ..Default::default()
                },
                |c| s.draw(c),
            );
        };
        frame(&mut studio, vec![]);
        for (i, y) in [199., 229., 199., 199.].into_iter().enumerate() {
            let pos = pos2(70., y);
            frame(&mut studio, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    &mut studio,
                    vec![Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
            assert_eq!(
                studio.tree.selected.as_ref().unwrap().port,
                if i == 1 { "COM8" } else { "COM7" }
            );
            assert_eq!(studio.draft.is_some(), i == 3);
        }
        frame(&mut studio, vec![]);
        let mut d = studio.draft.unwrap();
        assert_eq!(d.cfg.mode, 1);
        assert!(d.cfg.name.is_empty());
        assert!(!d.valid(&studio.tree));
        d.cfg.mode = 0;
        d.sync();
        assert_eq!(d.cfg.name, "COM7");
        assert!(d.valid(&studio.tree));
    }
    #[test]
    fn virtual_pair_button_opens_without_creating() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        studio.rx = mpsc::channel().1;
        let mut frame = |events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(r(0., 0., 1010., 708.)),
                    events,
                    ..Default::default()
                },
                |c| studio.draw(c),
            );
        };
        let pos = pos2(870., 22.);
        frame(vec![]);
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        frame(vec![]);
        assert!(studio.desk.pair_visible());
        assert!(studio.draft.is_none());
    }
    #[test]
    fn concurrent() {
        let t = Tree::default();
        let mut a = Pane::new(1, Draft::new(demo_source()));
        let mut b = Pane::new(2, Draft::new(demo_source()));
        a.start(&t);
        b.start(&t);
        std::thread::sleep(Duration::from_millis(450));
        a.poll();
        b.poll();
        assert!(a.total > 0 && b.total > 0);
        a.stop();
        assert!(b.running);
        for _ in 0..MAX + 1 {
            a.push(demo(0), "")
        }
        assert_eq!(a.rows.len(), MAX);
        assert_eq!(a.shown.front(), Some(&a.rows.front().unwrap().id));
    }
}
