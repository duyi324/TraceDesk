use super::*;
#[derive(Default)]
pub(super) struct LayoutState {
    pub mode: usize,
    pub zoom: Option<u64>,
    pub frames: HashMap<u64, Rect>,
    pub(super) x: Vec<f32>,
    pub(super) y: Vec<f32>,
}
fn cuts(ui: &mut Ui, a: Rect, count: usize, horizontal: bool, v: &mut Vec<f32>) {
    let (start, len, min, cursor) = if horizontal {
        (a.left(), a.width(), 302., CursorIcon::ResizeHorizontal)
    } else {
        (a.top(), a.height(), 180., CursorIcon::ResizeVertical)
    };
    let sep = (min / len.max(1.)).min(1. / count as f32);
    if v.len() != count + 1 {
        *v = (0..=count).map(|i| i as f32 / count as f32).collect();
    }
    for i in 1..count {
        let lo = v[i - 1] + sep;
        let hi = (1. - sep * (count - i) as f32).max(lo);
        v[i] = v[i].clamp(lo, hi);
        let t = start + v[i] * len;
        let bar = if horizontal {
            r(t - 5., a.top(), 10., a.height())
        } else {
            r(a.left(), t - 5., a.width(), 10.)
        };
        let grab = ui
            .interact(
                bar,
                ui.id().with(("split", horizontal, i)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(cursor);
        let active = grab.hovered() || grab.dragged();
        if grab.dragged() {
            if let Some(p) = grab.interact_pointer_pos() {
                let n = if horizontal { p.x } else { p.y };
                v[i] = ((n - start) / len.max(1.)).clamp(lo, (v[i + 1] - sep).max(lo));
                ui.ctx().request_repaint();
            }
        }
        if grab.double_clicked() {
            v[i] = (v[i - 1] + v[i + 1]) * 0.5;
        }
        let handle = if horizontal {
            vec2(4., 44.)
        } else {
            vec2(44., 4.)
        };
        fill(
            ui,
            Rect::from_center_size(bar.center(), handle),
            2,
            if active { BLUE } else { c(0xa7b9d2) },
        );
    }
}
fn bounded(mut rect: Rect, a: Rect) -> Rect {
    let size = rect.size().max(vec2(302., 180.)).min(a.size());
    rect.min = rect.min.max(a.min).min((a.max - size).max(a.min));
    Rect::from_min_size(rect.min, size)
}
impl LayoutState {
    pub fn arrange(&mut self, ui: &mut Ui, area: Rect, panes: &[Pane]) {
        self.frames
            .retain(|id, _| panes.iter().any(|p| p.id == *id));
        if self.zoom.is_some_and(|z| !panes.iter().any(|p| p.id == z)) {
            self.zoom = None
        }
        let n = panes.len();
        if n == 0 || self.zoom.is_some() {
            return;
        }
        if self.mode == 3 {
            for (i, p) in panes.iter().enumerate() {
                let frame = self.frames.entry(p.id).or_insert_with(|| {
                    Rect::from_min_size(
                        area.min + Vec2::splat((i % 6) as f32 * 26.),
                        area.size() * 0.74,
                    )
                });
                *frame = bounded(*frame, area);
            }
            return;
        }
        let cols = match self.mode {
            1 => 1,
            2 => n,
            _ => ((n as f32).sqrt().ceil() as usize)
                .min((area.width() / 310.).floor().max(1.) as usize),
        };
        let rows = n.div_ceil(cols);
        let grid = area.expand(5.);
        cuts(ui, grid, cols, true, &mut self.x);
        cuts(ui, grid, rows, false, &mut self.y);
        for (i, p) in panes.iter().enumerate() {
            let (x, y) = (i % cols, i / cols);
            let pt = |u: usize, v: usize| {
                grid.min + vec2(self.x[u] * grid.width(), self.y[v] * grid.height())
            };
            let rect = Rect::from_min_max(pt(x, y), pt(x + 1, y + 1)).shrink(5.);
            self.frames.insert(p.id, rect);
        }
    }
    pub fn pane(
        &mut self,
        ctx: &Context,
        area: Rect,
        p: &mut Pane,
        tree: &Tree,
        title: String,
        layout: &crate::dialogs::LayoutSpec,
    ) -> bool {
        let id = p.id;
        let zoom = self.zoom == Some(id);
        if self.zoom.is_some() && !zoom {
            return true;
        }
        let rect = if zoom { area } else { self.frames[&id] };
        if rect.width() < 12. || rect.height() < 12. {
            return true;
        }
        let mut visible = true;
        let mut next = rect;
        let floating = self.mode == 3 && !zoom;
        Area::new(Id::new(("monitor", id)))
            .fixed_pos(rect.min)
            .constrain(false)
            .movable(false)
            .default_size(rect.size())
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.set_max_size(rect.size());
                ui.set_clip_rect(rect.intersect(area));
                fill(ui, rect, 8, WHITE);
                border(ui, rect, 8, LINE);
                let head = r(
                    rect.left() + 6.,
                    rect.top() + 3.,
                    (rect.width() - 12.).max(0.),
                    30.,
                );
                let y = head.center().y;
                let button = |tag: &str, offset: f32, label: &str, hint: &str| {
                    let box_ = r(head.right() - offset, head.top() + 2., 26., 26.);
                    let res = ui
                        .interact(box_, ui.id().with(tag), Sense::click())
                        .on_hover_text(hint);
                    if res.hovered() {
                        fill(ui, box_, 5, ICE);
                    }
                    center(ui, box_, label, 16., if res.hovered() { BLUE } else { DIM });
                    res.clicked()
                };
                if button("close", 26., "×", "关闭会话") {
                    visible = false
                }
                let toggle = button(
                    "zoom",
                    55.,
                    if zoom { "−" } else { "□" },
                    if zoom { "还原" } else { "最大化" },
                );
                let dragbox = Rect::from_min_max(head.min, pos2(head.right() - 58., head.bottom()));
                let drag = ui
                    .interact(dragbox, ui.id().with("title"), Sense::click_and_drag())
                    .on_hover_cursor(if zoom {
                        CursorIcon::Default
                    } else {
                        CursorIcon::Grab
                    });
                if toggle || drag.double_clicked() {
                    self.zoom = if zoom { None } else { Some(id) };
                }
                if drag.dragged() && !zoom {
                    self.mode = 3;
                    next = bounded(rect.translate(drag.drag_delta()), area);
                    ctx.move_to_top(ui.layer_id());
                }
                ui.painter().circle_filled(
                    pos2(head.left() + 9., y),
                    3.5,
                    if p.running { TEAL } else { SUB },
                );
                ui.painter()
                    .with_clip_rect(dragbox.intersect(ui.clip_rect()))
                    .text(
                        pos2(head.left() + 20., y),
                        Align2::LEFT_CENTER,
                        title,
                        FontId::proportional(14.),
                        TEXT,
                    );
                ui.painter()
                    .hline(head.x_range(), head.bottom(), Stroke::new(1., LINE));
                let body = Rect::from_min_max(rect.min + vec2(9., 39.), rect.max - vec2(9., 10.));
                if body.is_positive() {
                    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
                        ui.set_clip_rect(body.intersect(area));
                        ui.set_width(body.width());
                        p.body(ui, tree, layout);
                    });
                }
                if !zoom {
                    let corner = Rect::from_min_size(rect.max - vec2(19., 19.), vec2(19., 19.));
                    for d in [5., 9., 13.] {
                        ui.painter().line_segment(
                            [rect.max - vec2(d, 3.), rect.max - vec2(3., d)],
                            Stroke::new(1.25, BLUE),
                        );
                    }
                    let mut handles = vec![(corner, CursorIcon::ResizeNwSe)];
                    if floating {
                        handles.extend([
                            (
                                r(rect.left(), rect.top(), 6., rect.height()),
                                CursorIcon::ResizeHorizontal,
                            ),
                            (
                                r(rect.right() - 6., rect.top(), 6., rect.height() - 19.),
                                CursorIcon::ResizeHorizontal,
                            ),
                            (
                                r(rect.left(), rect.top(), rect.width(), 5.),
                                CursorIcon::ResizeVertical,
                            ),
                            (
                                r(rect.left(), rect.bottom() - 7., rect.width() - 19., 7.),
                                CursorIcon::ResizeVertical,
                            ),
                        ]);
                    }
                    for (k, (hit, cursor)) in handles.into_iter().enumerate() {
                        let res = ui
                            .interact(hit, ui.id().with(("resize", k)), Sense::drag())
                            .on_hover_cursor(cursor);
                        if res.dragged() {
                            self.mode = 3;
                            let delta = res.drag_delta();
                            let min = vec2(302., 180.).min(area.size());
                            match k {
                                0 => {
                                    next.max = (next.max + delta).max(rect.min + min).min(area.max)
                                }
                                1 => {
                                    next.min.x = (next.min.x + delta.x)
                                        .min(next.right() - min.x)
                                        .max(area.left())
                                }
                                2 => {
                                    next.max.x = (next.max.x + delta.x)
                                        .max(next.left() + min.x)
                                        .min(area.right())
                                }
                                3 => {
                                    next.min.y = (next.min.y + delta.y)
                                        .min(next.bottom() - min.y)
                                        .max(area.top())
                                }
                                _ => {
                                    next.max.y = (next.max.y + delta.y)
                                        .max(next.top() + min.y)
                                        .min(area.bottom())
                                }
                            }
                            ctx.move_to_top(ui.layer_id());
                        }
                    }
                }
            });
        if !zoom && next != rect {
            self.frames.insert(id, next);
            ctx.request_repaint();
        }
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_splitter_and_resize_corner() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        studio.rx = mpsc::channel().1;
        for id in 1..=2 {
            studio.panes.push(Pane::new(id, Draft::new(demo_source())));
        }
        let frame = |s: &mut Studio, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(r(0., 0., 1280., 828.)),
                    events,
                    ..Default::default()
                },
                |c| s.draw(c),
            );
        };
        for _ in 0..4 {
            frame(&mut studio, vec![]);
        }
        let drag = |s: &mut Studio, from: Pos2, delta: Vec2| {
            let click = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            frame(s, vec![Event::PointerMoved(from)]);
            frame(s, vec![click(from, true)]);
            for i in 1..=5 {
                frame(s, vec![Event::PointerMoved(from + delta * (i as f32 / 5.))])
            }
            frame(s, vec![click(from + delta, false)]);
            frame(s, vec![]);
        };
        let details = || panel::PanelState::load(&ctx, Id::new("info")).unwrap().rect;
        let before = details();
        drag(&mut studio, before.center_top(), vec2(0., -95.));
        for _ in 0..3 {
            frame(&mut studio, vec![]);
        }
        let taller = details();
        assert!((taller.bottom() - before.bottom()).abs() < 1., "{taller:?}");
        assert!(
            taller.height() > before.height() + 90.,
            "{before:?} -> {taller:?}"
        );
        studio.tree.tab = 2;
        frame(&mut studio, vec![]);
        assert_eq!(details(), taller);
        drag(&mut studio, taller.center_top(), vec2(0., 95.));
        assert!((details().height() - before.height()).abs() < 1.);
        let a = studio.layout.frames[&1];
        let b = studio.layout.frames[&2];
        drag(&mut studio, a.right_center() + vec2(5., 0.), vec2(70., 0.));
        let resized = studio.layout.frames[&1];
        assert!(resized.width() > a.width() + 55., "{a:?} -> {resized:?}");
        assert!(studio.layout.frames[&2].width() < b.width() - 55.);
        drag(&mut studio, resized.max - vec2(5., 5.), vec2(-72., -93.));
        let floating = studio.layout.frames[&1];
        assert_eq!(studio.layout.mode, 3);
        assert!(
            floating.width() < resized.width() - 45. && floating.height() < resized.height() - 60.,
            "{resized:?} -> {floating:?}"
        );
        drag(&mut studio, floating.min + vec2(63., 16.), vec2(26., 38.));
        let moved = studio.layout.frames[&1];
        assert!(moved.left() > floating.left() + 16. && moved.top() > floating.top() + 20.);
    }
}
