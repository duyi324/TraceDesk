use super::*;
use crate::capture::FORMATS;

impl History {
    pub(super) fn window(&mut self, ctx: &Context) {
        let mut show = true;
        let bounds = ctx.screen_rect();
        let desired = (bounds.width() - 100.).clamp(825., 1160.);
        Window::new("录制浏览器")
            .id(Id::new("history-window"))
            .open(&mut show).collapsible(false)
            .min_width(823.).default_width(desired)
            .default_pos(bounds.center()-vec2(desired/2.,bounds.height().min(700.)*0.44))
            .show(ctx,|ui|{
                ui.set_min_width(820.);
                ui.spacing_mut().button_padding=vec2(8.,5.);
                ui.spacing_mut().item_spacing=vec2(7.,6.);
                ui.horizontal(|ui|{
                    if ui.add_enabled(self.job.is_none(),Button::new(RichText::new("打开 JSONL 分卷…").color(WHITE)).fill(BLUE)).clicked(){self.choose(false)}
                    if ui.add_enabled(self.job.is_none(),Button::new("恢复未完成录制…")).on_hover_text("另存有效 JSONL 行，保留源文件").clicked(){self.repair()}
                    if let Some(d)=&self.doc{
                        let src=&d.source;
                        ui.colored_label(BLUE,format!("{} 条   ·   {} 卷   ·   {:.1} MiB",src.rows,src.parts(),src.bytes as f64/1048576.));
                        ui.add(Label::new(RichText::new(src.name()).color(DIM)).truncate()).on_hover_text(format!("已有索引 {} 卷，重新建立 {} 卷",src.cached,src.parts()-src.cached));
                    }
                });
                if let Some(job)=&self.job{
                    ui.horizontal(|ui|{
                        ui.strong(job.name);
                        ui.add(ProgressBar::new(job.progress.fraction()).desired_width(300.).show_percentage());
                        if ui.button("取消").clicked(){job.progress.cancel()}
                    });
                    ctx.request_repaint_after(Duration::from_millis(25));
                }
                ui.separator();
                if let Some(d)=&mut self.doc{
                    let idle=self.job.is_none();
                    match ui.add_enabled_ui(idle,|ui|d.controls(ui)).inner{
                        Ok(Some(job))=>{
                            self.job=Some(job);self.error.clear();self.note.clear();
                            ctx.request_repaint();
                        }
                        Err(e)=>self.error=format!("{e:#}"),
                        _=>()
                    }
                }else if self.job.is_none(){
                    ui.add_space(20.);
                    ui.heading("查看整段录制，按需载入报文");
                    ui.label("可同时选择多个 JSONL 文件。分卷按文件名排列，源文件旁的 .tdx 用于加速下次打开。");
                    ui.colored_label(DIM,"异常关机后，选择“恢复未完成录制”，打开 .jsonl.part 并另存有效记录。请先停止写入原文件。");
                    ui.add_space(30.);
                }
                if !self.error.is_empty(){ui.colored_label(RED,&self.error);}
                else if !self.note.is_empty(){ui.colored_label(TEAL,&self.note);}
            });
        if !show {
            self.open = false;
            if let Some(d) = &mut self.doc {
                d.pause();
            }
            self.job = None;
        }
    }
}
impl Document {
    fn controls(&mut self, ui: &mut Ui) -> Result<Option<Job>> {
        let mut load = None;
        let mut play = false;
        let mut seek = false;
        let mut search = false;
        let mut analyze = None;
        let mut export = false;
        let rows = self.source.rows;

        ui.horizontal(|ui| {
            if ui
                .button(if self.last.is_some() {
                    "暂停"
                } else if self.end() {
                    "重播"
                } else {
                    "播放"
                })
                .clicked()
            {
                if self.last.is_some() {
                    self.pause()
                } else if self.end() {
                    load = Some(0);
                    play = true
                } else {
                    self.last = Some(Instant::now());
                    ui.ctx().request_repaint();
                }
            }
            ComboBox::from_id_salt("history-speed")
                .selected_text(format!("{}×", SPEED[self.speed]))
                .width(55.)
                .show_ui(ui, |ui| {
                    for (i, s) in SPEED.iter().enumerate() {
                        ui.selectable_value(&mut self.speed, i, format!("{s}×"));
                    }
                });
            if ui
                .add_enabled(self.next() > 1, Button::new("上一条"))
                .clicked()
            {
                self.pause();
                if self.selected > 0 {
                    self.select(self.selected - 1)
                } else {
                    load = Some(self.offset - 1)
                }
            }
            if ui.add_enabled(!self.end(), Button::new("下一条")).clicked() {
                self.pause();
                if self.selected + 1 < self.page.len() {
                    self.select(self.selected + 1)
                } else {
                    load = Some(self.offset + self.page.len())
                }
            }
            ui.separator();
            ui.weak("序号");
            ui.add(DragValue::new(&mut self.jump).range(1..=rows));
            if ui.button("跳转").clicked() {
                load = Some(self.jump - 1)
            }
            ui.separator();
            ui.add(
                TextEdit::singleline(&mut self.time)
                    .desired_width(150.)
                    .hint_text("时:分:秒.微秒"),
            )
            .on_hover_text("输入当前所选日期的时分秒，或完整 RFC3339 日期时间");
            seek = ui.button("按时间定位").clicked();
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.offset != 0, Button::new("上一页"))
                .clicked()
            {
                load = Some(self.offset.saturating_sub(PAGE))
            }
            let mut position = self.next();
            let old = ui.spacing().slider_width;
            ui.spacing_mut().slider_width = (ui.available_width() - 222.).max(160.);
            let slider = ui.add(
                Slider::new(&mut position, 1..=rows)
                    .show_value(false)
                    .integer(),
            );
            ui.spacing_mut().slider_width = old;
            if slider.changed() {
                self.pause();
                self.jump = position;
            }
            if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                load = Some(self.jump - 1);
            }
            ui.colored_label(DIM, format!("{} / {rows}", self.next()));
            if ui
                .add_enabled(self.offset + self.page.len() < rows, Button::new("下一页"))
                .clicked()
            {
                load = Some(self.offset + self.page.len())
            }
        });
        ui.horizontal(|ui| {
            for (i, label) in ["全部", "RX", "TX"].iter().enumerate() {
                ui.selectable_value(&mut self.dir, i, *label);
            }
            let edit = ui.add(
                TextEdit::singleline(&mut self.query)
                    .desired_width(190.)
                    .hint_text("HEX / ASCII / 来源"),
            );
            search = ui.button("查找下一条").clicked()
                || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
            if ui.button("从头查找").clicked() {
                search = true;
                self.jump = 0;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(
                    DIM,
                    format!(
                        "当前页   {} – {}",
                        self.offset + 1,
                        self.offset + self.page.len()
                    ),
                );
            });
        });
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
        fill(ui, header, 4, BG);
        for (x, label) in [
            (8., "序号"),
            (92., "时间"),
            (223., "方向"),
            (264., "来源"),
            (406., "长度"),
            (467., "数据预览 · HEX"),
        ] {
            text(ui, header.left() + x, header.center().y, label, 12., DIM);
        }
        let h = ((ui.ctx().screen_rect().height() - 420.).clamp(175., 475.) / 25.).floor() * 25.;
        let mut scroll = ScrollArea::vertical()
            .id_salt(("history-rows", self.offset))
            .auto_shrink([false, false])
            .max_height(h);
        if self.follow {
            self.follow = false;
            scroll = scroll.vertical_scroll_offset((self.selected as f32 * 25. - h * 0.5).max(0.));
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            scroll.show_rows(ui, 25., self.page.len(), |ui, range| {
                for i in range {
                    let p = &self.page[i];
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::click());
                    fill(
                        ui,
                        rect,
                        1,
                        merged_row(p.rx, i % 2 != 0, resp.hovered(), i == self.selected),
                    );
                    let x = rect.left();
                    let y = rect.center().y;
                    mono(ui, x + 8., y, self.offset + i + 1, 12., DIM);
                    mono(ui, x + 92., y, p.time.format("%H:%M:%S%.6f"), 12., DIM);
                    mono(
                        ui,
                        x + 223.,
                        y,
                        if p.rx { "RX" } else { "TX" },
                        13.,
                        if p.rx { TEAL } else { BLUE },
                    );
                    text(
                        ui,
                        x + 264.,
                        y,
                        p.source.chars().take(16).collect::<String>(),
                        12.,
                        TEXT,
                    );
                    mono(ui, x + 406., y, p.size(), 12., DIM);
                    let bytes = ((rect.width() - 475.) / 22.).max(1.) as usize;
                    mono(
                        ui,
                        x + 467.,
                        y,
                        hex(&p.data[..p.data.len().min(bytes)]),
                        12.,
                        TEXT,
                    );
                    if resp.double_clicked() {
                        analyze = Some((self.offset + i + 1, self.offset + i + 1))
                    }
                    if resp.clicked() {
                        self.pause();
                        self.select(i);
                        self.follow = false;
                    }
                }
            });
        });
        let selected = &self.page[self.selected];
        ui.add(
            Label::new(
                RichText::new(format!(
                    "#{}   {}    {}    {} B     {}",
                    self.next(),
                    selected.time.format("%Y-%m-%d  %H:%M:%S%.6f"),
                    selected.source,
                    selected.size(),
                    ascii(&selected.data[..selected.data.len().min(100)])
                ))
                .color(DIM),
            )
            .truncate(),
        );
        ui.separator();
        ui.horizontal_wrapped(|ui|{
            ui.label("选区");
            ui.add(DragValue::new(&mut self.low).range(1..=rows));
            ui.label("–");
            ui.add(DragValue::new(&mut self.high).range(1..=rows));
            if ui.button("设起点").clicked(){self.low=self.next()}
            if ui.button("设终点").clicked(){self.high=self.next()}
            if ui.button("全选").clicked(){self.low=1;self.high=rows;}
            if ui.button("载入分析").on_hover_text("载入选区的全部原始记录，最多 10000 条或 32 MiB。可使用协议、分帧、触发及时间轴").clicked(){analyze=Some((self.low,self.high))}
            ComboBox::from_id_salt("history-export").width(75.).selected_text(FORMATS[self.format].0).show_ui(ui,|ui|{
                for (i,f) in FORMATS.iter().enumerate(){ui.selectable_value(&mut self.format,i,f.0);}
            });
            export=ui.add(Button::new(RichText::new("导出选区").color(WHITE)).fill(BLUE)).clicked();
        });
        ui.colored_label(DIM,"方向和搜索内容用于查找和导出。双击单条或载入选区可进入分析窗口。回放不会向设备发送数据。");
        if let Some(first) = load {
            return Ok(Some(self.page_job(first, play)));
        }
        if let Some((lo, hi)) = analyze {
            return self.analyze(lo, hi).map(Some);
        }
        if search || seek || export {
            self.pause();
            let src = self.source.clone();
            let dir = self.dir;
            let query = self.query.clone();
            if search {
                let first = if self.jump == 0 { 0 } else { self.next() };
                self.jump = self.next();
                ensure!(first < rows, "已到末尾，请使用从头查找");
                return Ok(Some(Job::run("查找报文", move |p| {
                    let at = src.find(first, dir, &query, p)?;
                    Ok(Event::Page(at, src.range(at, PAGE, p)?))
                })));
            }
            if seek {
                let at = at_time(&self.time, &self.page[self.selected])?;
                return Ok(Some(Job::run("按时间定位", move |p| {
                    let first = src.seek_time(at, p)?;
                    Ok(Event::Page(first, src.range(first, PAGE, p)?))
                })));
            }
            ensure!(self.low <= self.high, "起点不能大于终点");
            let span = self.low - 1..self.high;
            let format = self.format;
            if let Some(dest) = rfd::FileDialog::new()
                .set_file_name(format!(
                    "Selection-{}-{}.{}",
                    self.low, self.high, FORMATS[format].1
                ))
                .save_file()
            {
                return Ok(Some(Job::run("流式导出", move |p| {
                    let n = src.export(&dest, format, span, dir, &query, p)?;
                    Ok(Event::Note(format!("已导出 {n} 条    {}", dest.display())))
                })));
            }
        }
        Ok(None)
    }
}
