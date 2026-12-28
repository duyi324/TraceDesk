use super::*;
pub(super) fn elapsed(a: &Packet, b: &Packet) -> String {
    let dt = b.time - a.time;
    let ms = dt
        .num_microseconds()
        .map(|v| v as f64 / 1000.)
        .unwrap_or_else(|| dt.num_milliseconds() as f64);
    format!("{ms:.3} ms")
}
fn changed(a: &[u8], b: &[u8]) -> usize {
    a.len().abs_diff(b.len()) + a.iter().zip(b).filter(|(x, y)| x != y).count()
}
impl Pane {
    pub(super) fn compare_dialog(&mut self, ctx: &Context) {
        let Some(current) = &self.inspect else { return };
        let mut close = false;
        let pop = dialog(&format!("bytes{}", self.id)).show(ctx, |ui| {
            ui.set_width(674.);
            ui.horizontal(|ui| {
                ui.heading(format!(
                    "报文 #{}   {}   {} B",
                    current.id,
                    if current.rx { "RX" } else { "TX" },
                    current.data.len()
                ));
                if ui.button("复制 HEX").clicked() {
                    ctx.copy_text(hex(&current.data))
                }
                if ui
                    .button("设为参考")
                    .on_hover_text("关闭后双击另一条报文进行比较")
                    .clicked()
                {
                    self.reference = Some(current.clone());
                    close = true;
                }
                if self.reference.is_some() && ui.button("取消参考").clicked() {
                    self.reference = None;
                }
                if ui.button("关闭").clicked() {
                    close = true
                }
            });
            let reference = self.reference.as_ref();
            if let Some(old) = reference {
                ui.label(format!(
                    "参考 #{}   {}   {} B      时间差 {}      {} 个字节位置不同",
                    old.id,
                    if old.rx { "RX" } else { "TX" },
                    old.data.len(),
                    elapsed(old, current),
                    changed(&old.data, &current.data)
                ));
                ui.colored_label(
                    DIM,
                    "每组上行为参考，下行为当前。橙色表示差异，-- 表示该位置没有字节。",
                );
            } else {
                ui.colored_label(
                    DIM,
                    "点击「设为参考」，再双击同一会话的另一条报文即可对比。",
                );
            }
            let len = current
                .data
                .len()
                .max(reference.map_or(0, |p| p.data.len()));
            ui.separator();
            let h = if reference.is_some() { 49. } else { 23. };
            ui.spacing_mut().item_spacing.y = 0.;
            ScrollArea::vertical()
                .id_salt((current.id, reference.map(|p| p.id)))
                .max_height(ctx.screen_rect().height() * 0.60)
                .show_rows(ui, h, len.div_ceil(16), |ui, range| {
                    for row in range {
                        let (rect, _) = ui.allocate_exact_size(vec2(652., h), Sense::hover());
                        if row % 2 == 0 {
                            fill(ui, rect, 3, c(0xf4f7fc));
                        }
                        let x = rect.left() + 4.;
                        let offset = row * 16;
                        mono(ui, x, rect.center().y, format!("{offset:06X}"), 13., DIM);
                        for (k, p) in reference
                            .into_iter()
                            .chain(std::iter::once(current))
                            .enumerate()
                        {
                            let y = rect.top() + 11.5 + 23. * k as f32;
                            let tint = if k == 0 && reference.is_some() {
                                DIM
                            } else {
                                TEXT
                            };
                            if reference.is_some() {
                                text(ui, x + 55., y, ["参考", "当前"][k], 12., tint);
                            }
                            for col in 0..(len - offset).min(16) {
                                let index = offset + col;
                                let diff = reference.is_some_and(|other| {
                                    other.data.get(index) != current.data.get(index)
                                });
                                let left = x + 92. + col as f32 * 25.;
                                if diff {
                                    fill(ui, r(left - 3., y - 10., 22., 20.), 3, c(0xffe2bb))
                                }
                                let value = p
                                    .data
                                    .get(index)
                                    .map_or_else(|| "--".into(), |v| format!("{v:02X}"));
                                mono(
                                    ui,
                                    left,
                                    y,
                                    value,
                                    14.,
                                    if diff { c(0x8c3700) } else { tint },
                                );
                            }
                            if offset < p.data.len() {
                                mono(
                                    ui,
                                    x + 500.,
                                    y,
                                    ascii(&p.data[offset..(offset + 16).min(p.data.len())]),
                                    13.,
                                    tint,
                                );
                            }
                        }
                    }
                });
        });
        if close || pop.should_close() {
            self.inspect = None;
        }
    }
}
#[test]
fn comparison_handles_shorter_frames_and_reverse_time() {
    assert_eq!(changed(&[1, 2, 3], &[1, 9]), 2);
    assert_eq!(changed(&[], &[1]), 1);
    let a = demo(1);
    let mut b = a.clone();
    b.time -= chrono::Duration::microseconds(12345);
    assert_eq!(elapsed(&a, &b), "-12.345 ms");
}
