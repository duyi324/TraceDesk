use super::*;
impl Decoder {
    pub(in crate::studio) fn controls(&mut self, ui: &mut Ui, details: bool) {
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("protocol kind")
                .width(125.)
                .selected_text(KINDS[self.kind])
                .show_ui(ui, |ui| {
                    for (i, k) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *k);
                    }
                });
            ui.label("起始偏移");
            ui.add(DragValue::new(&mut self.start).range(0..=65535));
            match self.kind {
                0 => {
                    ui.checkbox(&mut self.ethernet, "以太网帧")
                        .on_hover_text("从 Ethernet + IPv4 / IPv6 提取单段 TCP 负载，无分片重组");
                }
                1 => {
                    ui.weak("SocketCAN 小端 / SLCAN / ID#数据");
                }
                2 => {
                    ui.weak("按线格式显示候选值，未指定 .proto");
                }
                _ => {
                    ui.checkbox(&mut self.big, "大端");
                    ui.checkbox(&mut self.packed, "紧凑排列")
                        .on_hover_text("取消后按 1 / 2 / 4 / 8 字节自然对齐");
                    if ui.button("导入声明").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("字段声明", &["txt", "h"])
                            .pick_file()
                        {
                            let load = || -> Result<String> {
                                ensure!(std::fs::metadata(&path)?.len() <= 8192, "声明最多 8 KiB");
                                Ok(std::fs::read_to_string(path)?
                                    .trim_start_matches('\u{feff}')
                                    .to_string())
                            };
                            match load() {
                                Ok(s) => {
                                    self.schema = s;
                                    self.problem.clear()
                                }
                                Err(e) => self.problem = e.to_string(),
                            }
                        }
                    }
                }
            }
        });
        if self.kind == 3 {
            if !self.problem.is_empty() {
                ui.colored_label(RED, &self.problem);
            }
            ui.add(
                TextEdit::multiline(&mut self.schema)
                    .desired_rows(if details { 2 } else { 1 })
                    .font(TextStyle::Monospace)
                    .desired_width(ui.available_width())
                    .char_limit(8192)
                    .hint_text("uint16_t id; float value; char name[8];"),
            );
        }
    }
    pub(in crate::studio) fn inspector(
        &mut self,
        ui: &mut Ui,
        p: &Packet,
        offset: &mut usize,
        word: &mut usize,
    ) {
        self.controls(ui, true);
        match self.decode(&p.data) {
            Err(e) => {
                ui.colored_label(RED, e.to_string());
            }
            Ok(fields) => {
                ui.horizontal(|ui| {
                    let (head, _) = ui.allocate_exact_size(vec2(445., 22.), Sense::hover());
                    for (dx, label) in [
                        (0., "偏移"),
                        (56., "长度"),
                        (105., "字段"),
                        (298., "解析值"),
                    ] {
                        text(ui, head.left() + 5. + dx, head.center().y, label, 12., DIM);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("复制解析结果").clicked() {
                            ui.ctx().copy_text(
                                fields
                                    .iter()
                                    .map(|f| {
                                        format!("{}\t{}\t{}\t{}", f.at, f.size, f.name, f.value)
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            );
                        }
                    });
                });
                let height = if p.data.len() <= 32 { 218. } else { 130. };
                ScrollArea::vertical()
                    .id_salt("decoded")
                    .max_height(height)
                    .show_rows(ui, 22., fields.len(), |ui, range| {
                        for i in range {
                            let f = &fields[i];
                            let (rect, hit) =
                                ui.allocate_exact_size(vec2(653., 22.), Sense::click());
                            let active =
                                (*offset >= f.at && *offset < f.at + f.size) || hit.hovered();
                            fill(
                                ui,
                                rect,
                                3,
                                if active {
                                    ICE
                                } else if i % 2 == 0 {
                                    BG
                                } else {
                                    WHITE
                                },
                            );
                            let x = rect.left() + 5.;
                            let y = rect.center().y;
                            mono(ui, x, y, format!("{:04X}", f.at), 12., BLUE);
                            mono(ui, x + 56., y, f.size, 12., DIM);
                            text(
                                ui,
                                x + 105.,
                                y,
                                f.name.chars().take(21).collect::<String>(),
                                12.,
                                TEXT,
                            );
                            mono(
                                ui,
                                x + 298.,
                                y,
                                f.value.chars().take(43).collect::<String>(),
                                12.,
                                TEAL,
                            );
                            if hit.clicked() {
                                *offset = f.at.min(p.data.len().saturating_sub(1));
                                *word = match f.size {
                                    2 | 4 | 8 => f.size,
                                    _ => 1,
                                };
                                self.jump = Some(*offset);
                            }
                            hit.on_hover_text(format!(
                                "{}   {}\n{}",
                                f.name,
                                f.value,
                                preview(&p.data[f.at..f.at + f.size])
                            ));
                        }
                    });
            }
        }
    }
}
