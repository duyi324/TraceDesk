use super::*;
#[derive(Default)]
pub(super) struct Scope {
    pub fft: bool,
    pub hz: f64,
    channel: usize,
    separate: bool,
    back: f32,
    markers: [Option<usize>; 2],
    next: usize,
}
fn spectrum(input: &[f64]) -> Vec<f64> {
    // Hann window, mean removal and coherent-gain correction for a single-sided amplitude spectrum.
    let n = input.len();
    if n < 8 || !n.is_power_of_two() {
        return Vec::new();
    }
    let mean = input.iter().sum::<f64>() / n as f64;
    let tau = std::f64::consts::TAU;
    let mut a = vec![(0., 0.); n];
    let mut gain = 0.;
    for (i, x) in input.iter().enumerate() {
        let w = 0.5 - 0.5 * (tau * i as f64 / n as f64).cos();
        gain += w;
        a[i.reverse_bits() >> (usize::BITS - n.trailing_zeros())] = ((x - mean) * w, 0.);
    }
    let mut step = 2;
    while step <= n {
        let (si, co) = (-tau / step as f64).sin_cos();
        for chunk in a.chunks_exact_mut(step) {
            let (mut re, mut im) = (1., 0.);
            for j in 0..step / 2 {
                let (x, y) = chunk[j];
                let (u, v) = chunk[j + step / 2];
                let (r, s) = (re * u - im * v, re * v + im * u);
                chunk[j] = (x + r, y + s);
                chunk[j + step / 2] = (x - r, y - s);
                (re, im) = (re * co - im * si, re * si + im * co);
            }
        }
        step *= 2;
    }
    a[..=n / 2]
        .iter()
        .enumerate()
        .map(|(i, (x, y))| x.hypot(*y) / gain * if i == 0 || i == n / 2 { 1. } else { 2. })
        .collect()
}
fn plot_line(
    ui: &Ui,
    rect: Rect,
    values: impl Iterator<Item = Option<f64>>,
    count: usize,
    lo: f64,
    hi: f64,
    color: Color32,
) {
    let painter = ui.painter_at(rect);
    let mut pts = Vec::new();
    let flush = |pts: &mut Vec<Pos2>| {
        if pts.len() == 1 {
            painter.circle_filled(pts[0], 2., color);
        } else if !pts.is_empty() {
            painter.add(Shape::line(std::mem::take(pts), Stroke::new(1.65, color)));
        }
        pts.clear();
    };
    for (k, v) in values.enumerate() {
        if let Some(v) = v {
            let x = rect.left() + rect.width() * k as f32 / count.saturating_sub(1).max(1) as f32;
            let y = rect.bottom() - rect.height() * ((v - lo) / (hi - lo)) as f32;
            pts.push(pos2(x, y));
        } else {
            flush(&mut pts);
        }
    }
    flush(&mut pts);
}
impl Assistant {
    pub(super) fn graph(&mut self, ui: &mut Ui, p: &Protocol) {
        let s = &mut self.scope;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.paused.is_some() {
                    "继续"
                } else {
                    "冻结"
                })
                .clicked()
            {
                self.paused = if self.paused.is_some() {
                    None
                } else {
                    Some(self.parser.rows.clone())
                };
                s.back = 0.;
                s.markers = [None; 2];
                s.next = 0;
            }
            ui.selectable_value(&mut s.fft, false, "波形");
            ui.selectable_value(&mut s.fft, true, "FFT");
            ui.label("点数");
            ui.add(DragValue::new(&mut self.window).range(20..=4096).speed(5.));
            if s.fft {
                ComboBox::from_id_salt("fft-channel")
                    .width(80.)
                    .selected_text(&p.fields[s.channel].name)
                    .show_ui(ui, |ui| {
                        for (i, f) in p.fields.iter().enumerate() {
                            ui.selectable_value(&mut s.channel, i, &f.name);
                        }
                    });
                ui.label("采样率 Hz");
                ui.add(DragValue::new(&mut s.hz).range(0.0..=1e9).max_decimals(4))
                    .on_hover_text("填写传感器等间隔采样率，0 表示按频点显示");
            } else {
                ui.checkbox(&mut s.separate, "独立量程");
                if ui.button("清游标").clicked() {
                    s.markers = [None; 2];
                    s.next = 0;
                }
                if ui.button("复位").clicked() {
                    self.window = 250;
                    s.back = 0.;
                    s.markers = [None; 2];
                    s.next = 0;
                }
            }
        });
        let rows = self.paused.as_ref().unwrap_or(&self.parser.rows);
        if !s.fft {
            ui.horizontal_wrapped(|ui| {
                for (i, f) in p.fields.iter().enumerate() {
                    let v = rows
                        .back()
                        .and_then(|r| r.values[i])
                        .map_or("—".into(), |x| format!("{x:.3}"));
                    ui.checkbox(
                        &mut self.enabled[i],
                        RichText::new(format!("{}  {v} {}", f.name, f.unit))
                            .color(COLORS[i])
                            .strong(),
                    );
                }
            });
        }
        let end =
            rows.len() - ((s.back.round() as usize).min(rows.len().saturating_sub(self.window)));
        let start = end.saturating_sub(self.window);
        let n = end - start;
        if s.fft {
            let size = if n < 16 { 0 } else { 1usize << n.ilog2() };
            if size == 0 {
                ui.weak("至少需要 16 个连续的等间隔样本。");
                return;
            }
            let Some(input) = rows
                .range(end - size..end)
                .map(|r| r.values[s.channel])
                .collect::<Option<Vec<_>>>()
            else {
                ui.colored_label(RED, "当前区间有缺失点，请缩小窗口或切换通道。");
                return;
            };
            let bins = spectrum(&input);
            let peak = (1..bins.len())
                .max_by(|&i, &j| bins[i].total_cmp(&bins[j]))
                .unwrap();
            let freq = |k: usize| {
                if s.hz > 0. {
                    format!("{:.4} Hz", s.hz * k as f64 / size as f64)
                } else {
                    format!("频点 {k}")
                }
            };
            ui.label(format!(
                "{size} 点 · Hann 窗    峰值 {}    幅值 {:.5} {}",
                freq(peak),
                bins[peak],
                p.fields[s.channel].unit
            ));
            let (rect, resp) =
                ui.allocate_exact_size(ui.available_size().max(vec2(130., 72.)), Sense::hover());
            fill(ui, rect, 5, c(0xf5f8fd));
            let plot = Rect::from_min_max(rect.min + vec2(68., 12.), rect.max - vec2(16., 25.));
            let hi = (bins[peak] * 1.12).max(bins[0] * 1.12).max(1e-12);
            for k in 0..=4 {
                let u = k as f32 / 4.;
                let y = plot.bottom() - plot.height() * u;
                ui.painter().hline(plot.x_range(), y, Stroke::new(1., LINE));
                ui.painter().text(
                    pos2(plot.left() - 5., y),
                    Align2::RIGHT_CENTER,
                    format!("{:.2e}", hi * u as f64),
                    FontId::monospace(11.),
                    DIM,
                );
                ui.painter().text(
                    pos2(plot.left() + plot.width() * u, plot.bottom() + 4.),
                    if k == 4 {
                        Align2::RIGHT_TOP
                    } else {
                        Align2::LEFT_TOP
                    },
                    freq(k * size / 8),
                    FontId::monospace(11.),
                    DIM,
                );
            }
            plot_line(
                ui,
                plot,
                bins.iter().copied().map(Some),
                bins.len(),
                0.,
                hi,
                COLORS[s.channel],
            );
            if let Some(pt) = resp.hover_pos().filter(|p| plot.contains(*p)) {
                let k =
                    (((pt.x - plot.left()) / plot.width()) * (size / 2) as f32).round() as usize;
                resp.on_hover_text(format!("{}   {:.6}", freq(k), bins[k]));
            }
            return;
        }
        let active: Vec<_> = (0..p.fields.len()).filter(|&i| self.enabled[i]).collect();
        if n == 0 || active.is_empty() {
            ui.weak("等待数值样本，请检查协议或显示通道。");
            return;
        }
        if let [Some(a), Some(b)] = s.markers {
            if let (Some(a), Some(b)) = (rows.get(a), rows.get(b)) {
                let mut label = format!("B − A   Δt {:.3} ms", (b.us - a.us) as f64 / 1000.);
                for &i in &active {
                    if let (Some(x), Some(y)) = (a.values[i], b.values[i]) {
                        label.push_str(&format!(
                            "   {} {:+.4} {}",
                            p.fields[i].name,
                            y - x,
                            p.fields[i].unit
                        ));
                    }
                }
                ui.add(Label::new(RichText::new(label.clone()).color(TEXT)).truncate())
                    .on_hover_text(label);
            }
        } else {
            ui.weak("滚轮缩放 · 拖动平移 · 单击依次放置 A / B 游标并冻结");
        }
        let (rect, resp) = ui.allocate_exact_size(
            ui.available_size().max(vec2(130., 76.)),
            Sense::click_and_drag(),
        );
        fill(ui, rect, 6, c(0xf5f8fd));
        let plot = Rect::from_min_max(rect.min + vec2(72., 9.), rect.max - vec2(14., 23.));
        let dx = plot.width() / n.saturating_sub(1).max(1) as f32;
        let ticks = (plot.width() / 94.).clamp(2., 10.) as usize;
        let painter = ui.painter_at(rect);
        for i in 0..=ticks {
            let k = i * (n - 1) / ticks;
            let x = plot.left() + k as f32 * dx;
            painter.vline(x, plot.y_range(), Stroke::new(1., LINE));
            painter.text(
                pos2(x, plot.bottom() + 5.),
                if i == ticks {
                    Align2::RIGHT_TOP
                } else {
                    Align2::LEFT_TOP
                },
                format!("#{}", rows[start + k].seq),
                FontId::monospace(11.),
                DIM,
            );
        }
        let groups = if s.separate { active.len() } else { 1 };
        for g in 0..groups {
            let cols = if s.separate {
                &active[g..g + 1]
            } else {
                &active[..]
            };
            let h = plot.height() / groups as f32;
            let lane = r(plot.left(), plot.top() + g as f32 * h, plot.width(), h);
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for row in rows.range(start..end) {
                for &i in cols {
                    if let Some(v) = row.values[i] {
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
            }
            if !lo.is_finite() {
                continue;
            }
            let pad = ((hi - lo) * 0.09).max(hi.abs() * 1e-7).max(0.001);
            lo -= pad;
            hi += pad;
            let lines = (h / 42.).clamp(1., 6.) as usize;
            for k in 0..=lines {
                let t = k as f32 / lines as f32;
                let y = lane.bottom() - t * h;
                painter.hline(lane.x_range(), y, Stroke::new(1., LINE));
                let value = lo + (hi - lo) * t as f64;
                if h > 24. || k == lines {
                    painter.text(
                        pos2(
                            lane.left() - 6.,
                            if h <= 15. {
                                lane.center().y
                            } else {
                                y.clamp(lane.top() + 7., lane.bottom() - 7.)
                            },
                        ),
                        Align2::RIGHT_CENTER,
                        if value.abs() > 99999. {
                            format!("{value:.1e}")
                        } else {
                            format!("{value:.3}")
                        },
                        FontId::monospace(11.),
                        if s.separate { COLORS[cols[0]] } else { DIM },
                    );
                }
            }
            for &i in cols {
                plot_line(
                    ui,
                    lane,
                    rows.range(start..end).map(|row| row.values[i]),
                    n,
                    lo,
                    hi,
                    COLORS[i],
                );
            }
        }
        for (i, k) in s.markers.iter().enumerate() {
            if let Some(k) = k.filter(|v| (start..end).contains(v)) {
                let x = plot.left() + (k - start) as f32 * dx;
                painter.vline(x, plot.y_range(), Stroke::new(1.5, BLUE));
                painter.text(
                    pos2(x, plot.top()),
                    Align2::CENTER_TOP,
                    ["A", "B"][i],
                    FontId::monospace(14.),
                    BLUE,
                );
            }
        }
        let mut freeze = false;
        if resp.dragged() {
            s.back = (s.back + resp.drag_delta().x / dx)
                .clamp(0., rows.len().saturating_sub(self.window) as f32);
            freeze = true;
        }
        if let Some(pt) = resp.hover_pos().filter(|p| plot.contains(*p)) {
            let idx = start + (((pt.x - plot.left()) / dx).round() as usize).min(n - 1);
            let row = &rows[idx];
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll != 0. {
                let ratio = (plot.right() - pt.x) / plot.width();
                let old = self.window;
                self.window = ((old as f32 * if scroll > 0. { 0.8 } else { 1.25 }).round()
                    as usize)
                    .clamp(20, 4096);
                s.back = (s.back + (n as f32 - self.window as f32) * ratio)
                    .clamp(0., rows.len().saturating_sub(self.window) as f32);
                freeze = true;
            }
            if resp.clicked() {
                s.markers[s.next] = Some(idx);
                s.next ^= 1;
                freeze = true;
            }
            painter.vline(
                plot.left() + (idx - start) as f32 * dx,
                plot.y_range(),
                Stroke::new(1., DIM),
            );
            let mut tip = format!("#{}   {}", row.seq, row.at);
            for &i in &active {
                if let Some(v) = row.values[i] {
                    tip.push_str(&format!(
                        "\n{}  {v:.5} {}",
                        p.fields[i].name, p.fields[i].unit
                    ));
                }
            }
            resp.on_hover_text(tip);
        }
        if freeze && self.paused.is_none() {
            self.paused = Some(self.parser.rows.clone());
        }
    }
}
#[test]
fn calibrated_tone() {
    let x: Vec<_> = (0..1024)
        .map(|i| 4. + 2. * (std::f64::consts::TAU * 32. * i as f64 / 1024.).sin())
        .collect();
    let y = spectrum(&x);
    assert!((y[32] - 2.).abs() < 1e-8 && y[0] < 1e-8);
    assert_eq!(y.len(), 513);
}
