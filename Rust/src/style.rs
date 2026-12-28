use eframe::egui::*;
pub type C = Color32;
pub const fn c(rgb: u32) -> C {
    C::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
pub const NAV: C = c(0x111e34);
pub const PANEL: C = c(0x20334f);
pub const SUB: C = c(0x9bb0cc);
pub const BG: C = c(0xeff3f8);
pub const WHITE: C = C::WHITE;
pub const TEXT: C = c(0x182b44);
pub const DIM: C = c(0x64768f);
pub const LINE: C = c(0xdfe7f1);
pub const MINT: C = c(0x44dfc5);
pub const TEAL: C = c(0x007c70);
pub const BLUE: C = c(0x355fd1);
pub const ICE: C = c(0xeaf0ff);
pub const GREEN: C = c(0xdff8f1);

pub fn merged_row(rx: bool, alternate: bool, hovered: bool, selected: bool) -> C {
    let shades = if rx {
        [0xf1fcf8, 0xe0f6ef, 0xceefe6, 0xb9e8da]
    } else {
        [0xf3f6ff, 0xe5edff, 0xd7e4ff, 0xc5d8ff]
    };
    c(shades[if selected {
        3
    } else if hovered {
        2
    } else {
        alternate as usize
    }])
}

#[test]
fn merged_rows_keep_direction_and_state_distinct() {
    let mut seen = Vec::new();
    for rx in [true, false] {
        for (alt, hover, selected) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let color = merged_row(rx, alt, hover, selected);
            assert!(!seen.contains(&color));
            seen.push(color);
        }
        assert_eq!(
            merged_row(rx, true, true, true),
            merged_row(rx, false, false, true)
        );
    }
}
pub fn setup(ctx: &Context, font: usize) {
    let mut f = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\msyh.ttc") {
        f.font_data
            .insert("yahei".into(), FontData::from_owned(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            f.families.get_mut(&family).unwrap().push("yahei".into())
        }
    }
    if let Ok(bytes) = std::fs::read(
        std::path::Path::new(r"C:\Windows\Fonts")
            .join(["consola.ttf", "consolab.ttf", "cour.ttf"][font.min(2)]),
    ) {
        f.font_data
            .insert("consolas".into(), FontData::from_owned(bytes).into());
        f.families
            .get_mut(&FontFamily::Monospace)
            .unwrap()
            .insert(0, "consolas".into());
    }
    ctx.set_fonts(f);
    ctx.set_visuals(Visuals::light());
    ctx.style_mut(|s| {
        s.visuals.window_fill = WHITE;
        s.visuals.panel_fill = BG;
        s.visuals.selection.bg_fill = c(0xb7dbfa);
        s.visuals.widgets.inactive.weak_bg_fill = BG;
        s.visuals.widgets.hovered.weak_bg_fill = ICE;
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.interact_size.y = 30.;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
    });
}
pub fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn fill(ui: &Ui, rect: Rect, rad: u8, col: C) {
    ui.painter().rect_filled(rect, rad, col);
}
pub fn border(ui: &Ui, rect: Rect, rad: u8, col: C) {
    ui.painter()
        .rect_stroke(rect, rad, Stroke::new(1., col), StrokeKind::Inside);
}
pub fn text(ui: &Ui, x: f32, y: f32, s: impl ToString, sz: f32, col: C) {
    ui.painter().text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s.to_string(),
        FontId::proportional(sz),
        col,
    );
}
pub fn mono(ui: &Ui, x: f32, y: f32, s: impl ToString, sz: f32, col: C) {
    ui.painter().text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s.to_string(),
        FontId::monospace(sz),
        col,
    );
}
pub fn center(ui: &Ui, rect: Rect, s: &str, sz: f32, col: C) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        s,
        FontId::proportional(sz),
        col,
    );
}
pub fn icon(ui: &Ui, x: f32, y: f32, kind: usize, col: C) {
    let p = ui.painter();
    let pt = |u: f32, v: f32| pos2(x + u, y + v);
    let stroke = Stroke::new(1.65, col);
    let path = |pts: &[(i8, i8)]| {
        p.add(Shape::line(
            pts.iter().map(|(a, b)| pt(*a as f32, *b as f32)).collect(),
            stroke,
        ));
    };
    let dot = |u, v| {
        p.circle_filled(pt(u, v), 2., col);
    };
    match kind {
        0 => {
            path(&[(-7, -4), (7, -4), (3, -8)]);
            path(&[(7, 4), (-7, 4), (-3, 8)])
        }
        1 => path(&[(-9, 0), (-5, 0), (-2, -7), (2, 7), (5, 0), (9, 0)]),
        2 => {
            path(&[(0, 8), (0, -8), (-3, -5)]);
            path(&[(0, -8), (3, -5)]);
            path(&[(0, 4), (-6, 0), (-6, -4)]);
            path(&[(0, 1), (6, -2), (6, -5)]);
            dot(0., 7.);
            dot(-6., -4.);
            dot(6., -5.)
        }
        3 => path(&[(-5, -7), (7, 0), (-5, 7), (-5, -7)]),
        4 => {
            p.circle_stroke(pt(-2., -2.), 5.5, stroke);
            path(&[(2, 2), (7, 7)])
        }
        5 => {
            path(&[(-7, -4), (-7, 6), (7, 6), (7, -4)]);
            path(&[(0, -8), (0, 2), (-4, -2)]);
            path(&[(0, 2), (4, -2)])
        }
        6 => path(&[
            (-8, 6),
            (-8, -6),
            (-2, -6),
            (0, -3),
            (8, -3),
            (8, 6),
            (-8, 6),
        ]),
        7 => {
            path(&[(-7, -5), (7, -5)]);
            path(&[(-5, -2), (-4, 7), (4, 7), (5, -2)]);
            path(&[(-2, -8), (2, -8)])
        }
        8 => {
            path(&[(-3, -6), (-3, 6)]);
            path(&[(3, -6), (3, 6)])
        }
        9 => path(&[(-7, -6), (-7, 6), (7, 6), (7, -6), (-7, -6)]),
        10 => {
            path(&[(-7, 0), (7, 0)]);
            dot(-7., 0.);
            dot(7., 0.)
        }
        11 => {
            path(&[(-5, 2), (0, 7), (5, 2)]);
            path(&[(0, 7), (0, -7)])
        }
        12 => {
            path(&[(-5, -2), (0, -7), (5, -2)]);
            path(&[(0, -7), (0, 7)])
        }
        _ => {}
    }
}
pub fn click(ui: &Ui, rect: Rect, id: &str) -> Response {
    ui.interact(rect, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn btn(ui: &Ui, rect: Rect, id: &str, label: &str, bg: C, fg: C, kind: usize) -> bool {
    let response = click(ui, rect, id);
    fill(ui, rect, 7, bg);
    if bg == WHITE {
        border(ui, rect, 7, LINE)
    }
    if response.hovered() {
        fill(
            ui,
            rect,
            7,
            if bg == NAV || bg == PANEL {
                C::from_white_alpha(24)
            } else {
                C::from_black_alpha(14)
            },
        )
    }
    if kind < 13 {
        icon(ui, rect.left() + 17., rect.center().y, kind, fg);
    }
    center(
        ui,
        if kind < 13 {
            rect.translate(vec2(10., 0.))
        } else {
            rect
        },
        label,
        13.5,
        fg,
    );
    response.clicked()
}
pub fn edit(ui: &mut Ui, rect: Rect, id: &str, s: &mut String, hint: &str, dark: bool) -> Response {
    let (bg, fg) = if dark { (PANEL, WHITE) } else { (WHITE, TEXT) };
    fill(ui, rect, 7, bg);
    let response = ui.put(
        rect.shrink2(vec2(8., 2.)),
        TextEdit::singleline(s)
            .id_salt(id)
            .frame(false)
            .font(FontId::proportional(14.))
            .text_color(fg)
            .hint_text(RichText::new(hint).color(SUB))
            .vertical_align(Align::Center)
            .desired_width(rect.width() - 16.),
    );
    border(
        ui,
        rect,
        7,
        if response.has_focus() {
            if dark { MINT } else { BLUE }
        } else if dark {
            c(0x314662)
        } else {
            LINE
        },
    );
    response
}
pub fn combo(ui: &mut Ui, rect: Rect, id: &str, items: &[impl AsRef<str>], idx: &mut usize) {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let style = child.style_mut();
    style.visuals.override_text_color = Some(WHITE);
    style.visuals.widgets.inactive.weak_bg_fill = PANEL;
    style.visuals.widgets.hovered.weak_bg_fill = c(0x304663);
    style.visuals.widgets.active.weak_bg_fill = c(0x304663);
    style.visuals.widgets.open.weak_bg_fill = c(0x304663);
    style.visuals.widgets.inactive.fg_stroke.color = SUB;
    style.visuals.widgets.hovered.fg_stroke.color = MINT;
    style.spacing.interact_size.y = rect.height();
    style.spacing.button_padding = vec2(9., 4.);
    ComboBox::from_id_salt(id)
        .width(rect.width())
        .selected_text(items.get(*idx).map(|x| x.as_ref()).unwrap_or("未发现设备"))
        .show_ui(&mut child, |ui| {
            ui.visuals_mut().override_text_color = Some(TEXT);
            ui.visuals_mut().widgets.hovered.weak_bg_fill = ICE;
            for (i, item) in items.iter().enumerate() {
                ui.selectable_value(idx, i, item.as_ref());
            }
        });
}

pub fn dialog(id: &str) -> Modal {
    Modal::new(Id::new(id))
        .frame(
            Frame::new()
                .fill(WHITE)
                .inner_margin(22)
                .corner_radius(15)
                .stroke(Stroke::new(1., LINE))
                .shadow(Shadow {
                    offset: [0, 9],
                    blur: 28,
                    spread: 1,
                    color: C::from_black_alpha(48),
                }),
        )
        .backdrop_color(C::from_rgba_unmultiplied(12, 25, 48, 116))
}
pub fn heading(ui: &mut Ui, title: &str, hint: &str, kind: usize) {
    ui.set_width(462.);
    ui.spacing_mut().item_spacing = vec2(8., 9.);
    ui.visuals_mut().override_text_color = Some(TEXT);
    ui.visuals_mut().widgets.inactive.bg_fill = BG;
    ui.visuals_mut().widgets.inactive.corner_radius = 7.into();
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    ui.horizontal(|ui| {
        let (area, _) = ui.allocate_exact_size(vec2(38., 38.), Sense::hover());
        fill(ui, area, 11, ICE);
        icon(ui, area.center().x, area.center().y, kind, BLUE);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            ui.label(RichText::new(title).size(19.).strong().color(TEXT));
            ui.label(RichText::new(hint).size(12.5).color(DIM));
        });
    });
    ui.add_space(3.);
    ui.separator();
    ui.add_space(1.);
}
pub fn action(ui: &mut Ui, label: &str, primary: bool) -> bool {
    ui.add(
        Button::new(RichText::new(label).color(if primary { WHITE } else { TEXT }))
            .min_size(vec2(
                if label.chars().count() > 4 { 108. } else { 82. },
                34.,
            ))
            .corner_radius(7)
            .fill(if primary { BLUE } else { BG }),
    )
    .clicked()
}
pub fn segment(ui: &mut Ui, selected: bool, s: &str, width: f32) -> bool {
    let (rect, res) = ui.allocate_exact_size(vec2(width, 31.), Sense::click());
    fill(
        ui,
        rect,
        7,
        if selected {
            ICE
        } else if res.hovered() {
            LINE
        } else {
            BG
        },
    );
    if selected {
        border(ui, rect, 7, c(0xaec5fe))
    }
    center(ui, rect, s, 13., if selected { BLUE } else { TEXT });
    res.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
