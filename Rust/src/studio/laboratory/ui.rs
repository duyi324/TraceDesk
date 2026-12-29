use super::*;
use crate::lab::{Rule, Step};
use rfd::FileDialog;

fn primary(ui: &mut Ui, label: &str, allowed: bool) -> bool {
    ui.add_enabled(
        allowed,
        Button::new(RichText::new(label).color(WHITE))
            .fill(if allowed { BLUE } else { DIM })
            .min_size(vec2(92., 28.)),
    )
    .clicked()
}

fn syntax(ui: &mut Ui) {
    ui.colored_label(
        DIM,
        r"混合指令   文本直接写    [01 FF] 字节    \r\n 行尾    [??] 匹配任一字节",
    );
    ui.colored_label(
        DIM,
        "变量   {seq} 序号    {temp} 温度    {crc16} 追加 Modbus CRC    {echo} 应答时回显请求",
    );
}
fn divider(ui: &mut Ui) {
    let origin = ui.next_widget_position();
    ui.painter().vline(
        origin.x + 2.,
        origin.y..=origin.y + 248.,
        Stroke::new(1., LINE),
    );
    ui.add_space(6.);
}
fn list_button(ui: &mut Ui, selected: bool, title: &str) -> Response {
    ui.add_sized(
        [ui.available_width(), 25.],
        Button::new(RichText::new(title).color(if selected { BLUE } else { TEXT }))
            .fill(if selected { ICE } else { WHITE })
            .stroke(Stroke::NONE)
            .truncate(),
    )
}
fn entry(ui: &mut Ui, name: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.add_sized([63., 24.], Label::new(name));
        ui.add(
            TextEdit::singleline(value)
                .desired_width(ui.available_width())
                .margin(vec2(6., 5.)),
        );
    });
}
fn swap_controls<T>(ui: &mut Ui, items: &mut Vec<T>, selected: &mut usize) {
    if ui.add_enabled(*selected > 0, Button::new("上移")).clicked() {
        items.swap(*selected, *selected - 1);
        *selected -= 1;
    }
    if ui
        .add_enabled(*selected + 1 < items.len(), Button::new("下移"))
        .clicked()
    {
        items.swap(*selected, *selected + 1);
        *selected += 1;
    }
    if ui
        .add_enabled(!items.is_empty(), Button::new("移除"))
        .clicked()
    {
        items.remove(*selected);
        *selected = (*selected).min(items.len().saturating_sub(1));
    }
}
impl Lab {
    fn load(&mut self, s: Suite) {
        self.halt();
        self.suite = s;
        self.group = None;
        self.step = 0;
        self.rule = 0;
        self.error.clear();
        self.note = "方案已载入，手动启用规则或开始测试".into();
        self.page = 0;
    }
    fn imports(&mut self, ui: &mut Ui) -> Result<()> {
        let json = || FileDialog::new().add_filter("测试方案 JSON", &["json"]);
        ui.add_enabled_ui(!self.busy(), |ui| -> Result<()> {
            if ui.button("打开方案").clicked() {
                if let Some(path) = json().pick_file() {
                    self.load(lab::load_suite(&path)?)
                }
            }
            if ui
                .button("导入指令")
                .on_hover_text("以 CSV 或 Excel 的第一张表替换当前指令，保留应答规则")
                .clicked()
            {
                if let Some(path) = FileDialog::new()
                    .add_filter("CSV / Excel", &["csv", "xlsx", "xls"])
                    .pick_file()
                {
                    let mut suite = self.suite.clone();
                    suite.steps = lab::import_table(&path)?;
                    self.load(suite);
                }
            }
            Ok(())
        })
        .inner?;
        if ui.button("保存方案").clicked() {
            if let Some(path) = json().set_file_name("device.suite.json").save_file() {
                lab::save_suite(&path, &self.suite)?;
                self.note = "方案已保存".into();
                self.error.clear();
            }
        }
        if ui.button("导出指令 CSV").clicked() {
            if let Some(path) = FileDialog::new().set_file_name("commands.csv").save_file() {
                lab::export_table(&path, &self.suite.steps)?;
                self.note = "已导出，可用作 Excel 导入模板".into();
                self.error.clear();
            }
        }
        Ok(())
    }

    fn commands(&mut self, ui: &mut Ui, online: bool, target: &str) -> Result<Option<Vec<u8>>> {
        let mut send = None;
        let mut one = None;
        let mut test = false;
        let idle = !self.busy();
        let available = online && idle;
        ui.horizontal_wrapped(|ui| {
            ui.label("轮数");
            ui.add_enabled(
                idle,
                DragValue::new(&mut self.suite.rounds).range(1..=10000),
            );
            ui.add_enabled(
                idle,
                Checkbox::new(&mut self.suite.stop_on_failure, "失败即停"),
            );
            ui.colored_label(
                DIM,
                format!(
                    "共 {} 步",
                    self.suite.steps.len() * self.suite.rounds as usize
                ),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                test = primary(
                    ui,
                    if self.offline {
                        "开始全部测试"
                    } else {
                        "串口发送并测试"
                    },
                    available && !self.suite.steps.is_empty(),
                );
                ui.weak("按全部指令顺序执行");
            });
        });
        ui.separator();
        let mut groups = vec![];
        for step in &self.suite.steps {
            if !groups.contains(&step.group) {
                groups.push(step.group.clone())
            }
        }
        let steps = &mut self.suite.steps;
        ui.add_enabled_ui(idle, |ui| {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(228., 276.), Layout::top_down(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ComboBox::from_id_salt("groups")
                            .width(123.)
                            .selected_text(self.group.as_deref().unwrap_or("全部分组"))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.group, None, "全部分组");
                                for g in groups {
                                    ui.selectable_value(&mut self.group, Some(g.clone()), g);
                                }
                            });
                        if ui
                            .add_enabled(steps.len() < lab::MAX_STEPS, Button::new("＋ 新增"))
                            .clicked()
                        {
                            self.step = steps.len();
                            steps.push(Step {
                                group: self.group.clone().unwrap_or_else(|| "常用".into()),
                                name: format!("指令 {}", steps.len() + 1),
                                range: None,
                                ..Step::default()
                            });
                        }
                    });
                    let visible: Vec<_> = steps
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| self.group.as_ref().is_none_or(|g| g == &s.group))
                        .map(|(i, _)| i)
                        .collect();
                    if !visible.contains(&self.step) {
                        if let Some(i) = visible.first() {
                            self.step = *i
                        } else {
                            self.group = None;
                        }
                    }
                    ScrollArea::vertical()
                        .id_salt("cmds")
                        .auto_shrink([false, false])
                        .max_height(191.)
                        .show_rows(ui, 25., visible.len(), |ui, range| {
                            for n in range {
                                let i = visible[n];
                                let s = &steps[i];
                                let key = if n < 8 {
                                    format!("Alt+{}", n + 1)
                                } else {
                                    format!("#{}", i + 1)
                                };
                                if list_button(ui, i == self.step, &format!("{key}   {}", s.name))
                                    .on_hover_text(format!("{} / {}", s.group, s.send))
                                    .clicked()
                                {
                                    self.step = i
                                }
                            }
                        });
                    if available
                        && ui.ctx().top_layer_id() == Some(ui.layer_id())
                        && !ui.ctx().wants_keyboard_input()
                    {
                        for (n, key) in [
                            Key::Num1,
                            Key::Num2,
                            Key::Num3,
                            Key::Num4,
                            Key::Num5,
                            Key::Num6,
                            Key::Num7,
                            Key::Num8,
                        ]
                        .into_iter()
                        .take(visible.len())
                        .enumerate()
                        {
                            if ui.input_mut(|i| i.consume_key(Modifiers::ALT, key)) {
                                send = Some(visible[n]);
                                break;
                            }
                        }
                    }
                    ui.horizontal(|ui| swap_controls(ui, steps, &mut self.step));
                });
                divider(ui);
                ui.vertical(|ui| {
                    if let Some(s) = steps.get_mut(self.step) {
                        ui.horizontal(|ui| {
                            ui.label("分组");
                            if ui
                                .add(TextEdit::singleline(&mut s.group).desired_width(96.))
                                .changed()
                            {
                                self.group = None;
                            }
                            ui.label("名称");
                            ui.add(
                                TextEdit::singleline(&mut s.name)
                                    .desired_width(ui.available_width()),
                            );
                        });
                        entry(ui, "发送", &mut s.send);
                        entry(ui, "期望包含", &mut s.expect);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("超时");
                            ui.add(
                                DragValue::new(&mut s.timeout_ms)
                                    .range(10..=60000)
                                    .suffix(" ms"),
                            );
                            ui.label("重试");
                            ui.add(DragValue::new(&mut s.retries).range(0..=10).suffix(" 次"));
                            ui.label("间隔");
                            ui.add(
                                DragValue::new(&mut s.wait_ms)
                                    .range(0..=60000)
                                    .suffix(" ms"),
                            );
                        });
                        ui.horizontal(|ui| {
                            let mut on = s.range.is_some();
                            if ui.checkbox(&mut on, "校验首个 ASCII 数值").changed() {
                                s.range = on.then_some([0., 100.]);
                            }
                            if let Some([lo, hi]) = &mut s.range {
                                ui.add(DragValue::new(lo).speed(0.1));
                                ui.weak("至");
                                ui.add(DragValue::new(hi).speed(0.1));
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(available, Button::new("仅发送一次"))
                                .clicked()
                            {
                                send = Some(self.step)
                            }
                            if primary(ui, "测试当前指令", available) {
                                one = Some(self.step)
                            }
                        });
                        ui.colored_label(
                            DIM,
                            "期望留空时只检查写入。未匹配时等待超时，按重试次数再次发送。",
                        );
                        match lab::codec::encode(&s.send) {
                            Ok(data) => {
                                ui.add(
                                    Label::new(
                                        RichText::new(format!(
                                            "预览  {} B    {}",
                                            data.len(),
                                            hex(&data[..data.len().min(27)])
                                        ))
                                        .monospace()
                                        .color(BLUE),
                                    )
                                    .truncate(),
                                );
                            }
                            Err(e) => {
                                ui.colored_label(RED, e.to_string());
                            }
                        }
                    } else {
                        ui.weak("新增指令或从 CSV / Excel 导入");
                    }
                });
            });
        });
        syntax(ui);
        if test || one.is_some() {
            self.begin(target, one)?;
        }
        send.map(|i| lab::codec::encode(&self.suite.steps[i].send))
            .transpose()
    }
    fn rules(&mut self, ui: &mut Ui, online: bool) -> Result<()> {
        let mut enable = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(d) = &self.device {
                ui.colored_label(TEAL, format!("应答中   ·   命中 {} 次", d.hits));
                if ui
                    .add_enabled(!self.testing(), Button::new("停用并编辑"))
                    .clicked()
                {
                    self.device = None
                }
            } else if primary(
                ui,
                if self.offline {
                    "应用模拟规则"
                } else {
                    "开启串口自动应答"
                },
                online && !self.busy(),
            ) {
                enable = true
            }
            ui.weak(if self.offline {
                "模拟器接收本窗口 TX，返回 RX"
            } else {
                "收到 RX 后写出 TX，可连接虚拟串口对的一端"
            });
        });
        ui.separator();
        ui.add_enabled_ui(self.device.is_none() && !self.busy(), |ui|{
            let rules=&mut self.suite.rules;
            ui.horizontal_top(|ui|{
                ui.allocate_ui_with_layout(vec2(210.,260.),Layout::top_down(Align::Min),|ui|{
                    if ui.add_enabled(rules.len()<64, Button::new("＋ 新增规则")).clicked(){
                        self.rule=rules.len();rules.push(Rule::default());
                    }
                    ScrollArea::vertical().id_salt("rules").auto_shrink([false,false]).max_height(183.).show(ui,|ui|{
                        for (i,r) in rules.iter().enumerate(){
                            if list_button(ui,self.rule==i,&format!("{}   {}",i+1,r.name)).clicked(){self.rule=i}
                        }
                    });
                    ui.horizontal(|ui|swap_controls(ui,rules,&mut self.rule));
                });
                divider(ui);
                ui.vertical(|ui|{
                    if let Some(r)=rules.get_mut(self.rule){
                        entry(ui,"规则名",&mut r.name);
                        entry(ui,"匹配请求",&mut r.request);
                        entry(ui,"回复内容",&mut r.response);
                        ui.horizontal(|ui|{
                            ui.label("回复延迟");
                            ui.add(DragValue::new(&mut r.delay_ms).range(0..=60000).suffix(" ms"));
                        });
                        ui.add_space(12.);
                        ui.colored_label(DIM,"按字节匹配，最先完整匹配的请求生效。同一时刻命中多条时，以列表顺序为准。");
                        ui.colored_label(DIM,"避免两端对同一内容互相应答。停止任务会清空待发送队列。");
                    }else{ui.weak("新增规则，配对请求和回复。");}
                });
            });
        });
        syntax(ui);
        if enable {
            self.enable()?;
        }
        Ok(())
    }
    fn reports(&mut self, ui: &mut Ui) -> Result<()> {
        let Some(test) = &self.test else {
            ui.weak("在指令与测试中运行用例，这里会显示每一步的结果。");
            return Ok(());
        };
        let report = &test.report;
        let done = test.done();
        let mut export = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if report.cancelled {
                    "已取消"
                } else if !done {
                    "执行中"
                } else if report.success() {
                    "全部通过"
                } else {
                    "测试未通过"
                })
                .strong(),
            );
            ui.colored_label(TEAL, format!("通过  {}", report.passed));
            ui.colored_label(RED, format!("失败  {}", report.failed));
            ui.label(format!(
                "进度  {} / {}",
                report.results.len(),
                report.planned
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for ext in ["html", "csv", "json"] {
                    if ui
                        .add_enabled(done, Button::new(ext.to_ascii_uppercase()))
                        .clicked()
                    {
                        export = Some(ext)
                    }
                }
                ui.weak("导出报告");
            });
        });
        ui.add(
            ProgressBar::new(report.results.len() as f32 / report.planned as f32)
                .desired_height(5.)
                .fill(if report.failed > 0 { RED } else { TEAL }),
        );
        ScrollArea::vertical()
            .max_height(284.)
            .auto_shrink([false, false])
            .stick_to_bottom(!done)
            .show_rows(ui, 44., report.results.len(), |ui, range| {
                for i in range {
                    let t = &report.results[i];
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
                    fill(ui, rect, 4, if i % 2 == 0 { BG } else { WHITE });
                    let x = rect.left() + 8.;
                    let y = rect.top() + 12.;
                    text(
                        ui,
                        x,
                        y,
                        if t.passed { "通过" } else { "失败" },
                        13.,
                        if t.passed { TEAL } else { RED },
                    );
                    text(
                        ui,
                        x + 52.,
                        y,
                        format!(
                            "第 {} 轮  /  {}  {}",
                            t.round,
                            t.step,
                            t.name.chars().take(22).collect::<String>()
                        ),
                        13.,
                        TEXT,
                    );
                    text(
                        ui,
                        x + 350.,
                        y,
                        format!("{} ms    {} 次    {}", t.elapsed_ms, t.attempts, t.note),
                        13.,
                        DIM,
                    );
                    let line = format!("TX  {}     RX  {}", t.sent, t.received);
                    mono(
                        ui,
                        x + 52.,
                        y + 18.,
                        line.chars().take(89).collect::<String>(),
                        12.,
                        DIM,
                    );
                    resp.on_hover_text(format!("{}\n期望  {}\n说明  {}", line, t.expected, t.note));
                }
            });
        if let Some(ext) = export {
            if let Some(path) = FileDialog::new()
                .set_file_name(format!("TraceDesk-report.{ext}"))
                .save_file()
            {
                lab::save_report(&path, report, true)?;
                self.note = format!("报告已保存   {}", path.display());
                self.error.clear();
            }
        }
        Ok(())
    }
    fn files(&mut self, ui: &mut Ui, online: bool) -> Result<()> {
        ui.strong("原始文件发送");
        ui.colored_label(
            DIM,
            "按原始字节分块发送，不追加行尾或校验。进度只确认串口写入，不代表设备接收或保存成功。",
        );
        if ui
            .add_enabled(!self.busy(), Button::new("选择文件…"))
            .clicked()
        {
            if let Some(path) = FileDialog::new().pick_file() {
                self.size = std::fs::metadata(&path)?.len();
                self.file = Some(path);
                self.sent = 0;
            }
        }
        if let Some(path) = &self.file {
            ui.label(path.display().to_string());
        }
        ui.horizontal(|ui| {
            ui.label("分块大小");
            ui.add_enabled(
                !self.busy(),
                DragValue::new(&mut self.chunk).range(1..=4096).suffix(" B"),
            );
            ui.label("间隔");
            ui.add_enabled(
                !self.busy(),
                DragValue::new(&mut self.gap).range(0..=60000).suffix(" ms"),
            );
        });
        ui.add(
            ProgressBar::new(self.sent as f32 / self.size.max(1) as f32)
                .text(format!("{} / {} B", self.sent, self.size)),
        );
        if primary(
            ui,
            "发送文件",
            online && !self.busy() && self.file.is_some() && self.size != 0,
        ) {
            let t = Transfer::start(self.file.as_ref().unwrap(), self.chunk, self.gap)?;
            self.sent = 0;
            self.size = t.size;
            self.transfer = Some(t);
            self.note.clear();
            self.error.clear();
        }
        Ok(())
    }
}

impl Pane {
    pub(in crate::studio) fn lab_window(&mut self, ctx: &Context) {
        if !self.lab.open {
            return;
        }
        let mut open = true;
        let target = self.d.cfg.name.clone();
        let repeating = self.assistant.repeating();
        let online = self.connected() && !repeating;
        let lab = &mut self.lab;
        let mut send = None;
        Window::new(format!("设备实验室    /    {target}"))
            .id(Id::new(("lab",self.id))).open(&mut open)
            .default_width(814.).min_width(745.).resizable(false).collapsible(false)
            .default_pos(ctx.screen_rect().center()-vec2(407.,267.))
            .show(ctx,|ui|{
                ui.set_width(805.);
                ui.spacing_mut().item_spacing=vec2(7.,6.);
                ui.spacing_mut().button_padding=vec2(8.,5.);
                ui.horizontal(|ui|{
                    ui.colored_label(if online {TEAL}else{RED}, if repeating{"请先关闭定时发送"}else if !online{"尚未连接"}else if lab.offline{"内存模拟器  ·  不访问硬件"}else{"串口直连  ·  实际收发"});
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                        if let Err(e)=lab.imports(ui){lab.error=format!("{e:#}")}
                    });
                });
                ui.separator();
                ui.horizontal(|ui|{
                    for (i,label) in ["指令与测试","设备应答","执行报告","文件发送"].into_iter().enumerate(){
                        if segment(ui,lab.page==i,label,108.){lab.page=i}
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                        if lab.busy() && ui.add(Button::new(RichText::new("停止任务").color(RED)).fill(c(0xffebed))).clicked(){
                            lab.halt();lab.note="任务已停止".into();
                        }
                    });
                });
                ui.add_space(3.);
                ui.set_min_height(364.);
                let result=match lab.page{
                    0=>lab.commands(ui,online,&target).map(|bytes|send=bytes),
                    1=>lab.rules(ui,online),
                    2=>lab.reports(ui),
                    _=>lab.files(ui,online),
                };
                if let Err(e)=result {lab.error=format!("{e:#}")}
                ui.separator();
                if !lab.error.is_empty(){
                    ui.colored_label(RED,&lab.error);
                }else if lab.busy(){ui.colored_label(TEAL,"任务正在运行，关闭此窗口后继续执行。断开串口或停止全部可中止任务。");}
                else if !lab.note.is_empty(){ui.colored_label(DIM,&lab.note);}
                else{ui.colored_label(DIM,"在指令页按 Alt+1 至 Alt+8 发送当前分组的前八条指令。方案导入后需手动启动。");}
            });
        lab.open = open;
        if let Some(data) = send {
            self.send_serial(data)
        }
    }
}
