use super::*;
use std::fmt::Write;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
const THUMB: &str = "E4CC0E01EE7C60C74B8712D3E8F23C1252998534";
#[derive(Default)]
pub(super) struct Diagnostics {
    checks: Vec<(String, String, bool)>,
    devices: Vec<Device>,
    query: String,
    filter: usize,
    copy: bool,
    pub refreshing: bool,
}
struct Device {
    name: String,
    status: &'static str,
    group: usize,
    kind: &'static str,
    detail: Vec<(&'static str, String)>,
    search: String,
}
impl Device {
    fn from(n: &Node) -> Self {
        let mode = if n.port.is_empty() { 2 } else { 1 };
        let kind = if !n.peer.is_empty() {
            "虚拟串口"
        } else if mode == 1 {
            "串口"
        } else {
            "USB"
        };
        let (group, status, hint) = if !n.channel.is_empty() && !n.legacy {
            (1, "已匹配", n.diagnostic.as_str())
        } else if n.legacy {
            (2, "旧版通道", "通道通过旧版规则推断，请核对设备。")
        } else if n.tap() != 0 {
            (2, "缺少通道", n.diagnostic.as_str())
        } else if n.coverage(mode).is_some() {
            (2, "未挂载", "请检查监控驱动是否安装，重新连接设备后刷新。")
        } else {
            (
                3,
                "不适用",
                "设备未匹配当前内置规则，无需为此接口重复安装。",
            )
        };
        let name = n.title();
        let detail = vec![
            ("建议", hint.to_owned()),
            ("监控通道", n.channel.clone()),
            ("设备实例", n.id.clone()),
            ("驱动栈", n.stack.clone()),
            ("匹配信息", n.mapping.clone()),
            ("设备问题", n.problem.clone()),
        ];
        let search = format!("{name} {kind} {} {} {}", n.port, n.id, n.hw).to_uppercase();
        Self {
            name,
            status,
            group,
            kind,
            detail,
            search,
        }
    }
}
impl Diagnostics {
    fn scan(tree: &Tree) -> Self {
        let mut d = Self::default();
        let h = RegKey::predef(HKEY_LOCAL_MACHINE);
        let admin = elevated();
        d.checks.push((
            "管理员权限".into(),
            if admin { "已提权" } else { "未提权" }.into(),
            admin,
        ));
        for (store, label) in [("ROOT", "根证书"), ("TrustedPublisher", "受信任发布者")] {
            let ok = h
                .open_subkey(format!(
                    r"SOFTWARE\Microsoft\SystemCertificates\{store}\Certificates\{THUMB}"
                ))
                .is_ok();
            d.checks.push((
                label.into(),
                if ok { "已检测到" } else { "未检测到" }.into(),
                ok,
            ));
        }
        for svc in ["TraceSerial", "TraceUSB", "TracePair"] {
            let (label, ok) =
                match h.open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{svc}")) {
                    Ok(k) => match k.get_value::<u32, _>("Start") {
                        Ok(2) => ("已注册 · 自动", true),
                        Ok(3) => ("已注册 · 按需", true),
                        Ok(4) => ("已禁用", false),
                        _ => ("已注册", true),
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => ("未注册", false),
                    Err(_) => ("无法读取", false),
                };
            d.checks.push((svc.into(), label.into(), ok));
        }
        let pairs = crate::pairs::status();
        d.checks.push((
            "虚拟串口管理".into(),
            format!(
                "{}   ·   {}/{} 对在线",
                if pairs.ready { "就绪" } else { "未就绪" },
                pairs.list.iter().filter(|p| p.online).count(),
                pairs.list.len()
            ),
            pairs.ready,
        ));
        d.devices = tree
            .rows
            .iter()
            .filter(|n| {
                !tree.removed(&n.id)
                    && (!n.port.is_empty()
                        || n.id.to_ascii_uppercase().starts_with("USB\\")
                        || n.tap() != 0)
            })
            .map(Device::from)
            .collect();
        d.devices.sort_by_key(|n| match n.group {
            2 => 0,
            1 => 1,
            _ => 2,
        });
        d
    }
    fn report(&self) -> String {
        let mut s = format!(
            "TraceDesk {} · 默认测试证书 {THUMB}\n",
            env!("CARGO_PKG_VERSION")
        );
        for (k, v, _) in &self.checks {
            let _ = writeln!(s, "{k}  {v}");
        }
        for n in &self.devices {
            let _ = writeln!(s, "\n[{}] {}  {}", n.kind, n.name, n.status);
            for (k, v) in &n.detail {
                if !v.is_empty() {
                    let _ = writeln!(s, "{k}  {v}");
                }
            }
        }
        s
    }
}
impl Studio {
    pub(super) fn show_diagnostics(&mut self) {
        self.diagnostics = Some(Diagnostics::scan(&self.tree))
    }
    pub(super) fn diagnostic_dialog(&mut self, ctx: &Context) {
        let Some(d) = self.diagnostics.as_mut() else {
            return;
        };
        let mut close = false;
        let pop = dialog("driver-diagnostics").show(ctx, |ui| {
            ui.set_width(748.);
            ui.spacing_mut().item_spacing.y = 6.;
            ui.horizontal(|ui| {
                ui.heading("驱动诊断");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("关闭").clicked();
                    if ui
                        .button(if d.copy { "已复制" } else { "复制报告" })
                        .on_hover_text("包含设备实例 ID，分享前请核对")
                        .clicked()
                    {
                        ctx.copy_text(d.report());
                        d.copy = true;
                    }
                    if ui.button("重新检查").clicked() {
                        let _ = self.refresh.send(());
                        d.refreshing = true;
                    }
                });
            });
            ui.label(RichText::new("默认测试证书与驱动服务   ·   注册状态不代表已挂载").color(DIM))
                .on_hover_text(THUMB);
            for row in d.checks[..6].chunks(3) {
                ui.columns(3, |cols| {
                    for (col, (name, value, ok)) in cols.iter_mut().zip(row) {
                        Frame::new()
                            .fill(c(0xf3f6fb))
                            .corner_radius(6)
                            .inner_margin(9)
                            .show(col, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(name).color(TEXT).strong());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.colored_label(if *ok { TEAL } else { DIM }, value);
                                    });
                                });
                            });
                    }
                });
            }
            let (k, v, ok) = &d.checks[6];
            ui.horizontal(|ui| {
                ui.strong(k);
                ui.colored_label(if *ok { TEAL } else { DIM }, v);
            });
            ui.separator();
            ui.horizontal(|ui| {
                for (i, title) in ["全部", "已匹配", "待检查", "不适用"].iter().enumerate()
                {
                    let count = d.devices.iter().filter(|n| i == 0 || n.group == i).count();
                    ui.selectable_value(&mut d.filter, i, format!("{title}  {count}"));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut d.query)
                            .hint_text("搜索设备、COM、VID 或 PID")
                            .desired_width(215.),
                    );
                });
            });
            let q = d.query.trim().to_uppercase();
            let mut any = false;
            ScrollArea::vertical()
                .id_salt(("devices", d.filter, &q))
                .max_height((ctx.screen_rect().height() - 335.).clamp(160., 450.))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (idx, n) in d.devices.iter().enumerate().filter(|(_, n)| {
                        (d.filter == 0 || d.filter == n.group) && n.search.contains(&q)
                    }) {
                        any = true;
                        let id = ui.make_persistent_id(("driver-node", &n.detail[2].1));
                        let mut state = collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            id,
                            false,
                        );
                        let (rect, hit) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::click());
                        if hit.clicked() {
                            state.toggle(ui)
                        }
                        if hit.hovered() || idx % 2 == 0 {
                            fill(ui, rect, 4, if hit.hovered() { ICE } else { c(0xf6f8fc) })
                        }
                        let x = rect.left();
                        let y = rect.center().y;
                        let (bg, fg) = match n.group {
                            1 => (GREEN, TEAL),
                            2 => (c(0xfff0d9), c(0x925010)),
                            _ => (c(0xe9eef5), DIM),
                        };
                        let tag = r(rect.right() - 91., y - 11., 82., 22.);
                        fill(ui, tag, 5, bg);
                        center(ui, tag, n.status, 12., fg);
                        text(
                            ui,
                            x + 10.,
                            y,
                            if state.is_open() { "−" } else { "+" },
                            16.,
                            BLUE,
                        );
                        text(ui, x + 33., y, n.kind, 12., DIM);
                        ui.painter()
                            .with_clip_rect(rect.shrink2(vec2(100., 0.)).intersect(ui.clip_rect()))
                            .text(
                                pos2(x + 102., y),
                                Align2::LEFT_CENTER,
                                &n.name,
                                FontId::proportional(13.),
                                TEXT,
                            );
                        hit.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(&n.name);
                        state.show_body_unindented(ui, |ui| {
                            for (k, v) in &n.detail {
                                if !v.is_empty() {
                                    ui.horizontal_top(|ui| {
                                        ui.add_sized(
                                            [89., 20.],
                                            Label::new(RichText::new(*k).color(DIM)),
                                        );
                                        ui.add(Label::new(v).wrap().selectable(true));
                                    });
                                }
                            }
                        });
                    }
                    if !any {
                        ui.weak("没有匹配的设备");
                    }
                });
            ui.weak(if d.refreshing {
                "正在刷新…"
            } else {
                "点击设备行查看实例 ID、通道和驱动栈。复制报告会包含全部设备。"
            });
        });
        if close || pop.should_close() {
            self.diagnostics = None;
        }
    }
}

#[test]
fn group_by_channel_not_just_registration() {
    let mut n = Node::default();
    assert_eq!(Device::from(&n).group, 3);
    n.stack = "TraceSerial".into();
    assert_eq!(Device::from(&n).group, 2);
    n.channel = "TraceSerial0".into();
    assert_eq!(Device::from(&n).group, 1);
    n.legacy = true;
    assert_eq!(Device::from(&n).group, 2);
}
