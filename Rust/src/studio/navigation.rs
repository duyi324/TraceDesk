use super::*;
fn menu(ui: &mut Ui, label: &str, symbol: usize, add: impl FnOnce(&mut Ui)) {
    let response = ui
        .menu_button(
            RichText::new(format!("       {label}       ")).color(WHITE),
            |ui| {
                ui.set_min_width(160.);
                ui.spacing_mut().interact_size.y = 26.;
                ui.spacing_mut().button_padding = vec2(10., 6.);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = BG;
                ui.visuals_mut().widgets.hovered.weak_bg_fill = ICE;
                add(ui)
            },
        )
        .response;
    let p = response.rect.right_center() - vec2(11., 0.);
    ui.painter().add(Shape::line(
        vec![p - vec2(3., 1.), p + vec2(0., 2.), p + vec2(3., -1.)],
        Stroke::new(1.5, c(0xb7cdef)),
    ));
    icon(
        ui,
        response.rect.left() + 16.,
        response.rect.center().y,
        symbol,
        c(0xabc4ef),
    )
}
fn item(ui: &mut Ui, title: &str) -> bool {
    if ui.button(title).clicked() {
        ui.close_menu();
        true
    } else {
        false
    }
}
impl Studio {
    fn open_record(&mut self) {
        let Some(file) = rfd::FileDialog::new()
            .add_filter("TraceDesk", &["jsonl"])
            .pick_file()
        else {
            return;
        };
        match load(&file) {
            Ok(data) => {
                self.next += 1;
                let mut pane = Pane::new(self.next, Draft::new(demo_source()));
                if data.is_empty() {
                    self.notice = "没有可回放的报文".into();
                    return;
                }
                pane.d.modules = (0..views::VISUALS).collect();
                pane.load_record(
                    file.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    data,
                );
                self.panes.push(pane);
                self.layout.zoom = None;
            }
            Err(e) => self.notice = format!("打开失败 {e}"),
        }
    }
    pub(super) fn navigation(&mut self, ctx: &Context, open: &mut Option<Node>, wave: &mut bool) {
        TopBottomPanel::top("tools")
            .frame(
                Frame::new()
                    .fill(NAV)
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().interact_size.y = 29.;
                ui.horizontal(|ui| {
                    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.spacing_mut().button_padding = vec2(8., 3.);
                    let (a, _) = ui.allocate_exact_size(vec2(29., 29.), Sense::hover());
                    ui.painter()
                        .image(self.logo.id(), a, r(0., 0., 1., 1.), WHITE);
                    ui.label(RichText::new("TraceDesk").size(18.).strong().color(WHITE));
                    ui.add_space(8.);
                    if ui
                        .add(
                            Button::new(RichText::new("＋ 新建会话").color(WHITE))
                                .fill(BLUE)
                                .corner_radius(5),
                        )
                        .clicked()
                    {
                        *open = Some(
                            self.tree
                                .selected
                                .as_ref()
                                .filter(|n| self.tree.live(&n.id).is_some())
                                .cloned()
                                .or_else(|| {
                                    self.tree
                                        .rows
                                        .iter()
                                        .find(|n| {
                                            !self.tree.removed(&n.id)
                                                && (!n.port.is_empty()
                                                    || !n.channel.is_empty()
                                                    || n.net.is_some())
                                        })
                                        .cloned()
                                })
                                .unwrap_or_else(demo_source),
                        );
                    }
                    ui.scope(|ui| {
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = PANEL;
                        ui.visuals_mut().widgets.hovered.weak_bg_fill = c(0x314e76);
                        ui.visuals_mut().widgets.open.weak_bg_fill = c(0x314e76);
                        ui.horizontal(|ui| {
                            menu(ui, "工作区", 6, |ui| {
                                if item(ui, "保存或打开工作区…") {
                                    self.workspace.open = true
                                }
                                if item(ui, "打开记录 / 离线回放…") {
                                    self.open_record()
                                }
                                ui.separator();
                                if item(ui, "演示数据") {
                                    *open = Some(demo_source())
                                }
                            });
                            menu(ui, "设备", 2, |ui| {
                                if item(ui, "刷新设备") {
                                    let _ = self.refresh.send(());
                                }
                                if item(ui, "驱动诊断…") {
                                    self.show_diagnostics()
                                }
                                if item(ui, "虚拟串口管理…") {
                                    self.desk.open_pair()
                                }
                            });
                            menu(ui, "串口调试", 0, |ui| {
                                if item(ui, "虚拟设备 / 自动化测试…") {
                                    self.open_lab()
                                }
                                ui.separator();
                                ui.weak("选择串口 · 独占连接");
                                ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                                    for node in
                                        self.tree.rows.iter().filter(|n| {
                                            !n.port.is_empty() && !self.tree.removed(&n.id)
                                        })
                                    {
                                        if item(ui, &node.title()) {
                                            let mut d = Draft::new(node.clone());
                                            d.cfg.mode = 0;
                                            d.sync();
                                            self.draft = Some(d);
                                        }
                                    }
                                });
                                ui.separator();
                                if item(ui, "波形演示") {
                                    *wave = true
                                }
                            });
                            menu(ui, "视图", 1, |ui| {
                                ui.checkbox(&mut self.side, "设备浏览器");
                                ui.checkbox(&mut self.details, "设备详情");
                                ui.separator();
                                if item(ui, "原始数据显示设置…") {
                                    self.desk.draft = self.desk.layout.clone();
                                    self.desk.prefs = true;
                                }
                            });
                            menu(ui, "布局", 9, |ui| {
                                for (i, label) in
                                    ["平铺", "上下排列", "左右排列", "层叠 / 自由布局"]
                                        .iter()
                                        .enumerate()
                                {
                                    if ui.selectable_label(self.layout.mode == i, *label).clicked()
                                    {
                                        self.layout = Default::default();
                                        self.layout.mode = i;
                                        ui.close_menu();
                                    }
                                }
                            });
                        });
                    });
                    if ui
                        .add(Button::new(RichText::new("统一时间轴").color(WHITE)).fill(PANEL))
                        .clicked()
                    {
                        self.timeline.open = !self.timeline.open;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                Button::new(RichText::new("■  停止全部").color(c(0xffc5c6)))
                                    .fill(c(0x432b3c)),
                            )
                            .clicked()
                        {
                            for p in &mut self.panes {
                                p.stop()
                            }
                        }
                        if ui
                            .add(Button::new(RichText::new("虚拟串口").color(MINT)).fill(PANEL))
                            .on_hover_text("创建或移除虚拟串口对")
                            .clicked()
                        {
                            self.desk.open_pair()
                        }
                    });
                });
            });
        TopBottomPanel::bottom("status")
            .exact_height(28.)
            .frame(
                Frame::new()
                    .fill(c(0xe6edf7))
                    .inner_margin(Margin::symmetric(8, 2)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(24.);
                    if ui
                        .selectable_label(
                            self.details,
                            if self.details {
                                "收起详情"
                            } else {
                                "展开详情"
                            },
                        )
                        .on_hover_text("展开或收起设备详情")
                        .clicked()
                    {
                        self.details = !self.details
                    }
                    ui.separator();
                    ui.colored_label(
                        DIM,
                        format!(
                            "在线设备  {}",
                            self.tree
                                .rows
                                .iter()
                                .filter(|n| !self.tree.removed(&n.id))
                                .count()
                        ),
                    );
                    ui.separator();
                    let name = self
                        .tree
                        .selected
                        .as_ref()
                        .map(|n| n.title())
                        .unwrap_or_else(|| "未选择设备".into());
                    ui.add_sized(
                        [ui.available_width() - 260., 20.],
                        Label::new(RichText::new(name).color(TEXT))
                            .truncate()
                            .halign(Align::Min),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.colored_label(
                            TEAL,
                            format!(
                                "●  运行 {}/{}",
                                self.panes.iter().filter(|p| p.running).count(),
                                self.panes.len()
                            ),
                        );
                        let waiting = self.panes.iter().filter(|p| p.waiting).count();
                        if waiting > 0 {
                            ui.colored_label(DIM, format!("等待重连 {waiting}"));
                        }
                    });
                });
            });
        SidePanel::left("rail")
            .exact_width(36.)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(c(0xe6edf7))
                    .inner_margin(Margin::symmetric(3, 7)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                let rail = |ui: &mut Ui, on: bool, kind: usize, title: &str| {
                    let (rect, res) = ui.allocate_exact_size(vec2(30., 31.), Sense::click());
                    if on || res.hovered() {
                        fill(ui, rect, 5, if on { BLUE } else { WHITE });
                    }
                    let col = if on { WHITE } else { PANEL };
                    let p = rect.center();
                    if kind == 9 {
                        icon(ui, p.x, p.y, 9, col);
                        ui.painter()
                            .vline(p.x - 2., p.y - 6. ..=p.y + 6., Stroke::new(1.5, col));
                    } else {
                        icon(ui, p.x, p.y, kind, col);
                    }
                    res.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(title)
                        .clicked()
                };
                if rail(ui, self.side, 9, "展开或收起设备浏览器") {
                    self.side = !self.side
                }
                if rail(ui, false, 1, "驱动诊断") {
                    self.show_diagnostics()
                }
                if rail(ui, false, 6, "工作区") {
                    self.workspace.open = true
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    let count = self.panes.iter().filter(|p| p.running).count();
                    ui.label(RichText::new(format!("●\n{count}")).color(if count > 0 {
                        TEAL
                    } else {
                        DIM
                    }))
                    .on_hover_text("运行中的会话数");
                });
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rails_stay_available_when_collapsed() {
        let ctx = Context::default();
        let mut app = Studio::new(&ctx, None);
        app.rx = mpsc::channel().1;
        let frame = |s: &mut Studio, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(r(0., 0., 1010., 708.)),
                    events,
                    ..Default::default()
                },
                |c| s.draw(c),
            );
        };
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        for expected in [false, true] {
            for pos in [pos2(18., 66.), pos2(42., 694.)] {
                frame(&mut app, vec![Event::PointerMoved(pos)]);
                for pressed in [true, false] {
                    frame(
                        &mut app,
                        vec![Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::NONE,
                        }],
                    );
                }
                frame(&mut app, vec![]);
            }
            assert_eq!((app.side, app.details), (expected, expected));
        }
    }
}
