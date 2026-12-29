use super::*;
pub(crate) fn elapsed(a: &Packet, b: &Packet) -> String {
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
fn decode(bytes: &[u8], big: bool) -> (u64, i64, String) {
    let n = bytes.len();
    let mut value = 0u64;
    for i in 0..n {
        value = (value << 8) | u64::from(bytes[if big { i } else { n - i - 1 }]);
    }
    let shift = 64 - n * 8;
    let signed = ((value << shift) as i64) >> shift;
    let float = match n {
        4 => format!("{:.7e}", f32::from_bits(value as u32)),
        8 => format!("{:.12e}", f64::from_bits(value)),
        _ => "—".into(),
    };
    (value, signed, float)
}
fn inspector(ui: &mut Ui, p: &Packet, offset: &mut usize, word: &mut usize) {
    if p.data.is_empty() {
        return;
    }
    *offset = (*offset).min(p.data.len() - 1);
    ui.horizontal(|ui| {
        ui.label(RichText::new("数据检查器").strong());
        ui.label("偏移");
        ui.add(DragValue::new(offset).range(0..=p.data.len() - 1));
        for n in [1, 2, 4, 8] {
            ui.selectable_value(word, n, format!("{n} B"));
        }
        ui.weak("点击当前报文的字节定位");
    });
    if let Some(data) = p.data.get(*offset..*offset + *word) {
        ui.monospace(format!(
            "HEX  {}     BIN  {}",
            hex(data),
            data.iter()
                .map(|v| format!("{v:08b}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        Grid::new(("values", p.id))
            .num_columns(4)
            .min_col_width(118.)
            .show(ui, |ui| {
                for text in ["字节序", "无符号整数", "有符号整数", "浮点数"] {
                    ui.weak(text);
                }
                ui.end_row();
                for big in [false, true] {
                    let (u, s, f) = decode(data, big);
                    ui.colored_label(BLUE, if big { "大端 BE" } else { "小端 LE" });
                    ui.monospace(u.to_string());
                    ui.monospace(s.to_string());
                    ui.monospace(f);
                    ui.end_row();
                }
            });
    } else {
        ui.colored_label(DIM, "剩余字节不足，请减小读取长度或调整偏移。");
    }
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
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.d.decoder.inspect, false, "字节检查");
                ui.selectable_value(&mut self.d.decoder.inspect, true, "协议解码");
                if self.d.decoder.inspect {
                    ui.weak("点击字段定位字节");
                }
            });
            if self.d.decoder.inspect {
                self.d
                    .decoder
                    .inspector(ui, current, &mut self.offset, &mut self.word);
            } else {
                inspector(ui, current, &mut self.offset, &mut self.word);
            }
            ui.separator();
            let h = if reference.is_some() { 49. } else { 23. };
            ui.spacing_mut().item_spacing.y = 0.;
            let mut bytes = ScrollArea::vertical();
            if let Some(offset) = self.d.decoder.jump.take() {
                bytes = bytes.vertical_scroll_offset((offset / 16) as f32 * h);
            }
            bytes
                .id_salt((current.id, reference.map(|p| p.id)))
                .max_height(
                    (ctx.screen_rect().height() - if self.d.decoder.inspect { 490. } else { 375. })
                        .clamp(68., 480.),
                )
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
                                if (reference.is_none() || k == 1) && index < current.data.len() {
                                    let cell = r(left - 3., y - 10., 22., 20.);
                                    let hit = ui
                                        .interact(
                                            cell,
                                            ui.id().with(("byte", index)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    if hit.clicked() {
                                        self.offset = index;
                                    }
                                    if hit.hovered()
                                        || (self.offset..self.offset + self.word).contains(&index)
                                    {
                                        border(ui, cell, 3, BLUE);
                                    }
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
#[test]
fn signed_and_float_decode() {
    assert_eq!(decode(&[0xff, 0xfe], true).1, -2);
    assert_eq!(decode(&[0xff, 0xfe], false).0, 0xfeff);
    assert_eq!(
        decode(&[0, 0, 128, 63], false).2.parse::<f32>().unwrap(),
        1.
    );
    assert_eq!(decode(&[255; 8], true).1, -1);
}
