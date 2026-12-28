use crate::{capture::devices, style::*};
use eframe::egui::*;
use std::collections::{HashMap, HashSet};
use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

#[repr(C)]
struct Key {
    guid: [u8; 16],
    pid: u32,
}
#[link(name = "cfgmgr32")]
unsafe extern "system" {
    fn CM_Get_Device_ID_List_SizeW(size: *mut u32, filter: *const u16, flags: u32) -> u32;
    fn CM_Get_Device_ID_ListW(filter: *const u16, buf: *mut u16, size: u32, flags: u32) -> u32;
    fn CM_Locate_DevNodeW(node: *mut u32, id: *const u16, flags: u32) -> u32;
    fn CM_Get_DevNode_PropertyW(
        node: u32,
        key: *const Key,
        kind: *mut u32,
        buf: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> u32;
    fn CM_Get_DevNode_Status(status: *mut u32, problem: *mut u32, node: u32, flags: u32) -> u32;
}
const DEV: u128 = 0xa45c254edf1c4efd802067d146a850e0;
const BUS: u128 = 0x540b947e8b4045bca8a26a0b894cbda2;
const PARENT: u128 = 0x4340a6c593fa4706972c7b648008a5a7;
const DRIVER: u128 = 0xa8b865dd2e3d4094ad97e593a70c75d6;
fn prop(node: u32, g: u128, pid: u32) -> String {
    let mut guid = g.to_be_bytes();
    guid[..4].reverse();
    guid[4..6].reverse();
    guid[6..8].reverse();
    let key = Key { guid, pid };
    let mut kind = 0;
    let mut words = [0u16; 2048];
    let mut bytes = 4096;
    if unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &key,
            &mut kind,
            words.as_mut_ptr().cast(),
            &mut bytes,
            0,
        )
    } != 0
    {
        return String::new();
    }
    words[..bytes as usize / 2]
        .split(|c| *c == 0)
        .filter(|v| !v.is_empty())
        .map(String::from_utf16_lossy)
        .collect::<Vec<_>>()
        .join(" > ")
}
fn target(name: &str) -> String {
    let mut buf = [0u16; 1024];
    let w: Vec<_> = name.encode_utf16().chain([0]).collect();
    let n = unsafe { QueryDosDeviceW(w.as_ptr(), buf.as_mut_ptr(), 1024) };
    if n == 0 {
        return format!("查询失败({})", std::io::Error::last_os_error());
    }
    let path = String::from_utf16_lossy(
        buf[..n as usize]
            .split(|c| *c == 0)
            .next()
            .unwrap_or_default(),
    );
    normalize_target(&path)
}
fn normalize_target(path: &str) -> String {
    let Some((_, tag)) = path.split_once('@') else {
        return String::new();
    };
    let tag = tag.to_uppercase();
    if let Some(code) = tag.strip_prefix("ID.") {
        if !code.is_empty()
            && code.len() % 4 == 0
            && code.len() <= 1024
            && code.bytes().all(|c| c.is_ascii_hexdigit())
        {
            let units: Vec<u16> = code
                .as_bytes()
                .chunks_exact(4)
                .map(|v| u16::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap())
                .collect();
            if let Ok(id) = String::from_utf16(&units) {
                return format!("ID.{}", id.to_uppercase());
            }
        }
        return "实例标识无效".into();
    }
    tag
}
#[derive(Default, Clone)]
pub struct Node {
    pub id: String,
    pub parent: String,
    pub name: String,
    pub bus: String,
    pub hw: String,
    pub ids_all: String,
    pub compatible: String,
    pub class: String,
    pub port: String,
    pub peer: String,
    pub service: String,
    pub location: String,
    pub manufacturer: String,
    pub version: String,
    pub stack: String,
    pub pdo: String,
    pub problem: String,
    pub depth: usize,
    pub channel: String,
    pub mapping: String,
    pub diagnostic: String,
    pub net: Option<crate::net::Adapter>,
    pub legacy: bool,
}
impl Node {
    pub fn coverage(&self, mode: usize) -> Option<&str> {
        let supported: &[&str] = match mode {
            1 => &[
                r"USB\VID_0D28&PID_0202&MI_02",
                r"USB\VID_0D28&PID_0202&MI_04",
                r"FTDIBUS\COMPORT&VID_0403&PID_6001",
                r"FTDIBUS\COMPORT&VID_0403&PID_6015",
                r"USB\VID_1A86&PID_7523",
                r"USB\VID_1A86&PID_5523",
                r"USB\VID_10C4&PID_EA60",
                r"USB\VID_067B&PID_2303",
                r"ACPI\PNP0501",
            ],
            2 => &[r"USB\VID_0D28&PID_0202&MI_00", r"USB\MS_COMP_WINUSB"],
            _ => return None,
        };
        self.ids_all
            .split(" > ")
            .chain(self.compatible.split(" > "))
            .find(|id| supported.iter().any(|s| s.eq_ignore_ascii_case(id)))
    }
    pub fn tap(&self) -> usize {
        if !self.peer.is_empty() {
            return 1;
        }
        for s in self.stack.split(" > ") {
            if s.eq_ignore_ascii_case("TraceSerial") {
                return 1;
            }
            if s.eq_ignore_ascii_case("TraceUSB") {
                return 2;
            }
        }
        0
    }
    pub fn status(&self) -> &str {
        if !self.channel.is_empty() {
            if self.legacy {
                "单通道推断"
            } else {
                "已关联"
            }
        } else if self.tap() != 0 {
            "通道待确认"
        } else if self.stack.is_empty() {
            "未确定"
        } else {
            "未挂载监控驱动"
        }
    }
    pub fn ids(&self) -> String {
        let s = self.hw.to_ascii_uppercase();
        let mut tags = Vec::new();
        for (key, n) in [("VID_", 4), ("PID_", 4), ("MI_", 2)] {
            if let Some(v) = s.split_once(key).and_then(|v| v.1.get(..n)) {
                tags.push(format!("{} {}", &key[..key.len() - 1], v))
            }
        }
        tags.join("   ")
    }
    pub fn title(&self) -> String {
        if !self.peer.is_empty() {
            return format!("虚拟串口  {} ↔ {}", self.port, self.peer);
        }
        let name = if !self.bus.is_empty() && self.port.is_empty() {
            &self.bus
        } else {
            &self.name
        };
        if !self.port.is_empty() && !name.contains(&self.port) {
            format!("{name}  ({})", self.port)
        } else {
            name.clone()
        }
    }
    pub fn info(&self) -> Vec<(&'static str, String)> {
        vec![
            ("设备名称", self.name.clone()),
            ("总线报告名称", self.bus.clone()),
            ("硬件标识", self.ids()),
            ("硬件 ID", self.hw.clone()),
            (
                "匹配规则",
                self.coverage(1)
                    .or_else(|| self.coverage(2))
                    .unwrap_or("")
                    .to_string(),
            ),
            ("端口", self.port.clone()),
            ("配对端口", self.peer.clone()),
            ("类别", self.class.clone()),
            ("厂商", self.manufacturer.clone()),
            ("连接位置", self.location.clone()),
            ("驱动服务", self.service.clone()),
            ("驱动版本", self.version.clone()),
            ("设备状态", self.problem.clone()),
            ("驱动栈", self.stack.clone()),
            ("监控通道", format!("{}  {}", self.channel, self.status())),
            ("通道匹配", self.mapping.clone()),
            ("通道诊断", self.diagnostic.clone()),
            ("兼容 ID", self.compatible.clone()),
        ]
    }
}
fn associate(rows: &mut [Node], mode: usize, channels: &[(String, String)]) {
    let matching = rows
        .iter()
        .filter(|n| n.tap() == mode && n.peer.is_empty())
        .count();
    let physical: Vec<_> = channels
        .iter()
        .filter(|(name, _)| !name.starts_with("TracePairTap"))
        .collect();
    let matches = |n: &Node, key: &str| -> bool {
        if let Some(id) = key.strip_prefix("ID.") {
            return !id.is_empty() && n.id.eq_ignore_ascii_case(id);
        }
        if let Some(port) = key.strip_prefix("PORT.") {
            return mode == 1 && !port.is_empty() && n.port.eq_ignore_ascii_case(port);
        }
        !n.pdo.is_empty() && n.pdo.replace('\\', "_").eq_ignore_ascii_case(key)
    };
    let diagnostic = channels
        .iter()
        .map(|(name, key)| {
            format!(
                "{} → {}",
                name,
                if key.is_empty() {
                    "旧版无标识"
                } else {
                    key.as_str()
                }
            )
        })
        .collect::<Vec<_>>()
        .join("  ·  ");
    let mut links: Vec<Vec<usize>> = vec![vec![]; rows.len()];
    for (index, (_, key)) in channels.iter().enumerate() {
        let virtual_tap = channels[index].0.starts_with("TracePairTap");
        let mut candidates = rows.iter().enumerate().filter(|(_, n)| {
            n.tap() == mode && virtual_tap == !n.peer.is_empty() && matches(n, key)
        });
        if let Some((i, _)) = candidates.next() {
            if candidates.next().is_none() {
                links[i].push(index)
            }
        }
    }
    for (i, n) in rows.iter_mut().enumerate().filter(|(_, n)| n.tap() == mode) {
        n.channel.clear();
        n.legacy = false;
        n.diagnostic = diagnostic.clone();
        n.mapping = if let [k] = links[i].as_slice() {
            let (name, key) = &channels[*k];
            n.channel = name.clone();
            if key.starts_with("ID.") {
                "设备实例 ID"
            } else if key.starts_with("PORT.") {
                "串口号"
            } else {
                "物理设备对象名"
            }
        } else if n.peer.is_empty()
            && physical.len() == 1
            && matching == 1
            && physical[0].1.is_empty()
        {
            n.channel = physical[0].0.clone();
            n.legacy = true;
            "仅一个设备及旧版通道"
        } else if !n.peer.is_empty() {
            "虚拟端口的 TracePair 监控未就绪，请检查驱动并重启。"
        } else if physical.is_empty() {
            "驱动栈中已有过滤器，但未发现监控通道。请升级对应驱动并重启虚拟机。"
        } else if channels.iter().any(|(_, key)| key.is_empty()) {
            "存在无设备标识的旧通道，无法区分多个接口。请升级监控驱动并重启虚拟机。"
        } else {
            "驱动通道与当前接口无法唯一匹配。请刷新，若仍失败，请复制设备详情中的通道诊断。"
        }
        .into();
    }
}
fn ordered(nodes: &mut HashMap<String, Node>, parent: &str, depth: usize, out: &mut Vec<Node>) {
    let mut keys: Vec<_> = nodes
        .values()
        .filter(|n| n.parent == parent)
        .map(|n| (n.location.clone(), n.id.clone()))
        .collect();
    keys.sort();
    for (_, key) in keys {
        if let Some(mut n) = nodes.remove(&key) {
            n.depth = depth;
            out.push(n);
            ordered(nodes, &key, depth + 1, out)
        }
    }
}
fn present_ids() -> Result<Vec<u16>, String> {
    let mut count = 0;
    let null = std::ptr::null();
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut count, null, 256) } != 0 {
        return Err("无法枚举设备".into());
    }
    let mut data = vec![0u16; count as usize + 1024];
    if unsafe { CM_Get_Device_ID_ListW(null, data.as_mut_ptr(), data.len() as u32, 256) } != 0 {
        return Err("设备列表变化，请刷新".into());
    }
    Ok(data)
}
#[derive(Default)]
pub struct DeviceCache {
    ids: Vec<u16>,
    channels: Vec<String>,
    nodes: Vec<Node>,
    stamp: Option<std::time::Instant>,
}
impl DeviceCache {
    pub fn read(&mut self, refresh: bool) -> Result<Vec<Node>, String> {
        let ids = present_ids()?;
        let channels = (0..3)
            .flat_map(|mode| {
                devices(mode).into_iter().map(move |s| {
                    if mode == 0 {
                        s
                    } else {
                        format!("{}@{}", s, target(&s))
                    }
                })
            })
            .collect::<Vec<_>>();
        if refresh
            || self.ids != ids
            || self.channels != channels
            || self.stamp.is_none_or(|s| s.elapsed().as_secs() >= 12)
        {
            self.nodes = inspect(&ids)?;
            self.ids = ids;
            self.channels = channels;
            self.stamp = Some(std::time::Instant::now());
        }
        Ok(self.nodes.clone())
    }
}
pub fn scan() -> Result<Vec<Node>, String> {
    inspect(&present_ids()?)
}
fn inspect(data: &[u16]) -> Result<Vec<Node>, String> {
    let mut all = HashMap::new();
    let mut wanted = HashSet::new();
    for raw in data
        .split_inclusive(|x| *x == 0)
        .filter(|v| v.len() > 1 && v.last() == Some(&0))
    {
        let id = String::from_utf16_lossy(&raw[..raw.len() - 1]).to_uppercase();
        let mut d = 0;
        if unsafe { CM_Locate_DevNodeW(&mut d, raw.as_ptr(), 0) } != 0 {
            continue;
        }
        let class = prop(d, DEV, 9);
        let parent = prop(d, PARENT, 8).to_uppercase();
        if id.starts_with("USB\\")
            || class == "Ports"
            || class == "USB"
            || id.starts_with("HID\\VID_")
        {
            wanted.insert(id.clone());
        }
        all.insert(id, (d, parent, class));
    }
    // Include children of USB composite devices and storage interfaces.
    loop {
        let before = wanted.len();
        for (id, (_, parent, _)) in &all {
            if wanted.contains(parent) {
                wanted.insert(id.clone());
            }
        }
        if wanted.len() == before {
            break;
        }
    }
    let mut nodes = HashMap::new();
    for id in &wanted {
        let (d, parent, class) = &all[id];
        let d = *d;
        let port = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(format!(
                r"SYSTEM\CurrentControlSet\Enum\{}\Device Parameters",
                id
            ))
            .ok()
            .and_then(|k| k.get_value::<String, _>("PortName").ok())
            .filter(|s| s.starts_with("COM"))
            .unwrap_or_default();
        let mut name = prop(d, DEV, 14);
        if name.is_empty() {
            name = prop(d, DEV, 2)
        }
        let mut st = 0;
        let mut code = 0;
        let problem = if unsafe { CM_Get_DevNode_Status(&mut st, &mut code, d, 0) } != 0 {
            "未知".into()
        } else if code != 0 {
            format!("问题码 {code}")
        } else if st & 8 != 0 {
            "运行中".into()
        } else {
            "已枚举".into()
        };
        let ids_all = prop(d, DEV, 3);
        let hw = ids_all.split(" > ").next().unwrap_or_default().to_owned();
        let row = Node {
            id: id.clone(),
            parent: if wanted.contains(parent) {
                parent.clone()
            } else {
                String::new()
            },
            class: class.clone(),
            bus: prop(d, BUS, 4),
            hw,
            ids_all,
            compatible: prop(d, DEV, 4),
            name,
            port,
            manufacturer: prop(d, DEV, 13),
            version: prop(d, DRIVER, 3),
            service: prop(d, DEV, 6),
            location: prop(d, DEV, 15),
            stack: prop(d, BUS, 14).replace(r"\Driver\", ""),
            pdo: prop(d, DEV, 16),
            problem,
            ..Default::default()
        };
        nodes.insert(id.clone(), row);
    }
    let mut rows = vec![];
    ordered(&mut nodes, "", 0, &mut rows);
    for port in devices(0) {
        if !rows.iter().any(|n| n.port == port) {
            let target = crate::pairs::path(&port);
            if let Some(peer) = crate::pairs::peer(&port, &target) {
                rows.push(Node {
                    id: format!("TRACEPAIR/{port}/{peer}"),
                    port,
                    peer,
                    name: "TraceDesk 虚拟串口".into(),
                    service: "TracePair".into(),
                    stack: "TracePair".into(),
                    class: "Ports".into(),
                    problem: "运行中".into(),
                    pdo: target,
                    ..Default::default()
                });
                continue;
            }
            rows.push(Node {
                name: if matches!(
                    target.as_str(),
                    r"\Device\TracePair0" | r"\Device\TracePair1"
                ) {
                    "虚拟串口（旧驱动）"
                } else {
                    "系统串口"
                }
                .into(),
                id: port.clone(),
                port,
                ..Default::default()
            })
        }
    }
    for mode in [1, 2] {
        let channels: Vec<_> = devices(mode)
            .into_iter()
            .map(|s| {
                let t = target(&s);
                (s, t)
            })
            .collect();
        associate(&mut rows, mode, &channels)
    }
    Ok(rows)
}
#[derive(Default)]
pub struct Browser {
    pub open: bool,
    rows: Vec<Node>,
    selected: usize,
    query: String,
    filter: usize,
    collapsed: HashSet<String>,
    note: String,
    channels: Vec<String>,
}
impl Browser {
    pub fn refresh(&mut self) {
        self.open = true;
        let old = self.rows.get(self.selected).map(|n| n.id.clone());
        self.channels = devices(1);
        self.channels.extend(devices(2));
        match scan() {
            Ok(rows) => {
                self.rows = rows;
                self.note.clear();
                self.selected = self
                    .rows
                    .iter()
                    .position(|n| Some(&n.id) == old.as_ref())
                    .or_else(|| self.rows.iter().position(|n| n.tap() == 1))
                    .or_else(|| self.rows.iter().position(|n| !n.port.is_empty()))
                    .unwrap_or(0)
            }
            Err(e) => {
                self.rows.clear();
                self.note = e
            }
        }
    }
    pub fn label(&self, channel: &str) -> Option<String> {
        self.rows
            .iter()
            .find(|n| !channel.is_empty() && n.channel == channel)
            .map(|n| {
                format!(
                    "{}  ·  {}",
                    if n.port.is_empty() {
                        &n.service
                    } else {
                        &n.port
                    },
                    channel
                )
            })
    }
    fn report(&self) -> String {
        let mut lines = vec![format!("通道  {}", self.channels.join(", "))];
        for n in &self.rows {
            if n.tap() != 0 || !n.port.is_empty() || n.hw.to_uppercase().contains("VID_0D28") {
                lines.push(format!(
                    "{}  {}  {}  {}  {}  {}  {}",
                    n.title(),
                    n.hw,
                    n.port,
                    n.stack,
                    n.channel,
                    n.status(),
                    n.problem
                ));
            }
        }
        lines.join("\r\n")
    }
    pub fn show(&mut self, ctx: &Context, live: bool) -> Option<(usize, String)> {
        if !self.open {
            return None;
        }
        let mut result = None;
        let modal = dialog("tree").show(ctx, |ui| {
            ui.set_width(888.);
            ui.spacing_mut().item_spacing = vec2(8., 6.);
            ui.visuals_mut().override_text_color = Some(TEXT);
            ui.visuals_mut().extreme_bg_color = BG;
            ui.visuals_mut().widgets.inactive.corner_radius = 7.into();
            ui.visuals_mut().widgets.inactive.bg_fill = BG;
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
            ui.spacing_mut().interact_size.y = 29.;
            ui.spacing_mut().button_padding = vec2(10., 5.);
            ui.horizontal(|ui| {
                ui.label(RichText::new("设备浏览器").size(20.).color(TEXT).strong());
                ui.label(
                    RichText::new(format!(
                        "  {} 个节点   /   {} 个监控通道",
                        self.rows.len(),
                        self.channels.len()
                    ))
                    .color(DIM),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, "关闭", false) {
                        self.open = false
                    }
                    if action(ui, "刷新", false) {
                        self.refresh()
                    }
                    if action(ui, "复制诊断", false) {
                        ctx.copy_text(self.report());
                        self.note = "已复制通道与串口诊断信息".into()
                    }
                });
            });
            ui.add_space(7.);
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.query)
                        .desired_width(340.)
                        .margin(vec2(9., 7.))
                        .hint_text("搜索名称、COM、VID、PID 或驱动"),
                );
                for (i, s) in ["设备树", "全部串口", "已挂载监控驱动"].iter().enumerate() {
                    if segment(ui, self.filter == i, s, 94.) {
                        self.filter = i
                    }
                }
                if ui.button("重置视图").clicked() {
                    self.query.clear();
                    self.filter = 0;
                    self.collapsed.clear()
                }
            });
            ui.add_space(8.);
            let q = self.query.trim().to_uppercase();
            let flat = self.filter != 0 || !q.is_empty();
            let mut skip = usize::MAX;
            let mut visible = vec![];
            for (i, n) in self.rows.iter().enumerate() {
                if !flat && n.depth > skip {
                    continue;
                }
                skip = usize::MAX;
                if !flat && self.collapsed.contains(&n.id) {
                    skip = n.depth
                }
                if self.filter == 1 && n.port.is_empty() || self.filter == 2 && n.tap() == 0 {
                    continue;
                }
                if !q.is_empty()
                    && !format!(
                        "{} {} {} {} {} {} {} {}",
                        n.name,
                        n.bus,
                        n.port,
                        n.hw,
                        n.ids(),
                        n.service,
                        n.channel,
                        n.stack
                    )
                    .to_uppercase()
                    .contains(&q)
                {
                    continue;
                }
                visible.push(i);
            }
            if !visible.contains(&self.selected) {
                self.selected = visible.first().copied().unwrap_or(usize::MAX)
            }
            let h = (ctx.screen_rect().height() - 239.).clamp(330., 548.);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(432., h), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(432.);
                    ScrollArea::vertical()
                        .id_salt("attached")
                        .max_height(h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            if visible.is_empty() {
                                ui.label("没有匹配的设备");
                            }
                            for &idx in &visible {
                                let n = &self.rows[idx];
                                let depth = if flat { 0 } else { n.depth.min(6) };
                                let group = !flat
                                    && self.rows.get(idx + 1).is_some_and(|v| v.depth > n.depth);
                                let (row, res) =
                                    ui.allocate_exact_size(vec2(423., 45.), Sense::click());
                                let x = row.left() + depth as f32 * 14.;
                                let y = row.center().y;
                                if self.selected == idx {
                                    fill(ui, row, 7, ICE)
                                } else if res.hovered() {
                                    fill(ui, row, 7, BG)
                                }
                                if group {
                                    let t = if self.collapsed.contains(&n.id) {
                                        "+"
                                    } else {
                                        "−"
                                    };
                                    text(ui, x + 3., y, t, 16., BLUE)
                                }
                                icon(
                                    ui,
                                    x + 30.,
                                    y,
                                    if n.port.is_empty() { 2 } else { 0 },
                                    if n.tap() > 0 { TEAL } else { DIM },
                                );
                                let clip = Rect::from_min_max(
                                    pos2(x + 48., row.top()),
                                    pos2(row.right() - 9., row.bottom()),
                                )
                                .intersect(ui.clip_rect());
                                let paint = ui.painter().with_clip_rect(clip);
                                paint.text(
                                    pos2(x + 48., y - 9.),
                                    Align2::LEFT_CENTER,
                                    n.title(),
                                    FontId::proportional(14.),
                                    TEXT,
                                );
                                let mut line = n.ids();
                                if line.is_empty() {
                                    line = n.service.clone()
                                }
                                if n.tap() > 0 {
                                    line += &format!(
                                        "   {}",
                                        if n.channel.is_empty() {
                                            n.status()
                                        } else {
                                            &n.channel
                                        }
                                    )
                                }
                                paint.text(
                                    pos2(x + 48., y + 10.),
                                    Align2::LEFT_CENTER,
                                    line,
                                    FontId::monospace(12.),
                                    if n.tap() > 0 { TEAL } else { DIM },
                                );
                                if res.clicked() {
                                    if group
                                        && res.interact_pointer_pos().is_some_and(|p| p.x < x + 24.)
                                    {
                                        if !self.collapsed.remove(&n.id) {
                                            self.collapsed.insert(n.id.clone());
                                        }
                                    } else {
                                        self.selected = idx;
                                        self.note.clear()
                                    }
                                }
                                res.on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(n.title());
                            }
                        });
                });
                let (bar, _) = ui.allocate_exact_size(vec2(1., h), Sense::hover());
                fill(ui, bar, 0, LINE);
                ui.allocate_ui_with_layout(vec2(427., h), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(423.);
                    ui.spacing_mut().interact_size.y = 21.;
                    if let Some(n) = self.rows.get(self.selected) {
                        Frame::new()
                            .fill(if n.tap() > 0 { GREEN } else { BG })
                            .inner_margin(10)
                            .corner_radius(7)
                            .show(ui, |ui| {
                                ui.set_width(400.);
                                ui.label(
                                    RichText::new(format!("{}   {}", n.status(), n.channel))
                                        .color(if n.tap() > 0 { TEAL } else { TEXT })
                                        .strong(),
                                );
                            });
                        ScrollArea::vertical()
                            .id_salt(("device", self.selected))
                            .max_height(h - 108.)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (k, v) in n.info() {
                                    if v.is_empty() {
                                        continue;
                                    }
                                    ui.horizontal_top(|ui| {
                                        ui.add_sized(
                                            [98., 21.],
                                            Label::new(RichText::new(k).size(13.).color(DIM)),
                                        );
                                        ui.add(
                                            Label::new(RichText::new(&v).color(TEXT))
                                                .selectable(true)
                                                .wrap(),
                                        );
                                    });
                                    ui.add_space(2.);
                                }
                            });
                        ui.horizontal(|ui| {
                            if !n.port.is_empty()
                                && ui
                                    .add_enabled(
                                        !live,
                                        Button::new("选择直连（独占）").min_size(vec2(90., 34.)),
                                    )
                                    .clicked()
                            {
                                result = Some((0, n.port.clone()))
                            }
                            if !n.channel.is_empty()
                                && ui
                                    .add_enabled(
                                        !live,
                                        Button::new(
                                            RichText::new(if n.tap() == 1 {
                                                "选择串口监控"
                                            } else {
                                                "选择 USB 监控"
                                            })
                                            .color(WHITE),
                                        )
                                        .fill(BLUE)
                                        .min_size(vec2(100., 34.)),
                                    )
                                    .clicked()
                            {
                                result = Some((n.tap(), n.channel.clone()))
                            }
                            if action(ui, "复制硬件 ID", false) {
                                ctx.copy_text(n.hw.clone());
                                self.note = "硬件 ID 已复制".into()
                            }
                        });
                    }
                });
            });
            ui.separator();
            let mut msg = if live {
                "正在监控，请先停止再切换设备。"
            } else {
                "选择设备后点击右侧按钮。没有监控通道的设备只能查看信息或使用直连。"
            };
            if self.rows.get(self.selected).is_some_and(|n| n.legacy) {
                msg = "仅有一个同类通道与一个匹配节点，由数量推断。"
            }
            ui.label(
                RichText::new(if self.note.is_empty() {
                    msg
                } else {
                    &self.note
                })
                .color(DIM)
                .size(13.),
            );
        });
        if modal.should_close() || result.is_some() {
            self.open = false
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping() {
        let mut nodes = [
            Node {
                pdo: r"\Device\A".into(),
                stack: "TraceSerial > usbser".into(),
                ..Default::default()
            },
            Node {
                pdo: r"\Device\B".into(),
                stack: "TraceSerial > usbser".into(),
                ..Default::default()
            },
        ];
        associate(&mut nodes, 1, &[("TraceSerial1".into(), String::new())]);
        assert!(nodes.iter().all(|v| v.channel.is_empty()));
        associate(
            &mut nodes,
            1,
            &[
                ("TraceSerial2".into(), "_DEVICE_A".into()),
                ("TraceSerial1".into(), "_DEVICE_B".into()),
            ],
        );
        assert_eq!(nodes[1].channel, "TraceSerial1");
        assert_eq!(nodes[0].channel, "TraceSerial2");
    }
    #[test]
    fn dual_com_mapping() {
        let mut rows: Vec<_> = ["04", "02"]
            .into_iter()
            .enumerate()
            .map(|(i, mi)| Node {
                id: format!(r"USB\VID_0D28&PID_0202&MI_{mi}\8&2921347D&0&000{mi}"),
                port: format!("COM{}", 4 + i),
                stack: "TraceSerial > usbser".into(),
                ..Default::default()
            })
            .collect();
        let encoded = rows[1]
            .id
            .to_lowercase()
            .encode_utf16()
            .map(|c| format!("{c:04x}"))
            .collect::<String>();
        let key = normalize_target(&format!(r"\Device\TraceSerial1@ID.{encoded}"));
        associate(
            &mut rows,
            1,
            &[
                ("TraceSerial1".into(), key.clone()),
                (
                    "TraceSerial2".into(),
                    normalize_target(r"\Device\TraceSerial2@PORT.COM4"),
                ),
            ],
        );
        assert_eq!(rows[0].channel, "TraceSerial2");
        assert_eq!(rows[1].channel, "TraceSerial1");
        associate(
            &mut rows,
            1,
            &[
                ("TraceSerial1".into(), key.clone()),
                ("TraceSerial2".into(), key),
            ],
        );
        assert!(rows.iter().all(|n| n.channel.is_empty()));
        assert_eq!(
            normalize_target(r"\Device\TraceUSB2@ID.abc"),
            "实例标识无效"
        );
    }
    #[test]
    fn virtual_channels_are_isolated() {
        let mut rows = [
            Node {
                port: "COM11".into(),
                peer: "COM12".into(),
                ..Default::default()
            },
            Node {
                port: "COM12".into(),
                peer: "COM11".into(),
                ..Default::default()
            },
            Node {
                stack: "TraceSerial".into(),
                port: "COM5".into(),
                ..Default::default()
            },
        ];
        associate(
            &mut rows,
            1,
            &[
                ("TracePairTap12".into(), "PORT.COM12".into()),
                ("TraceSerial3".into(), "".into()),
                ("TracePairTap11".into(), "PORT.COM11".into()),
            ],
        );
        assert_eq!(rows[0].channel, "TracePairTap11");
        assert_eq!(rows[1].channel, "TracePairTap12");
        assert_eq!(rows[2].channel, "TraceSerial3");
        assert_eq!(rows[0].tap(), 1);
        assert!(rows[0].title().contains("COM12"));
    }
    #[test]
    fn inventory() {
        let nodes = scan().unwrap();
        assert!(!nodes.is_empty());
        assert!(nodes.iter().any(|n| !n.hw.is_empty()));
    }
}
