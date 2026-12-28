use super::*;
#[derive(Default)]
pub(super) struct Timeline {
    pub open: bool,
    dir: usize,
    disabled: HashSet<u64>,
    follow: bool,
    only_hits: bool,
    order: Vec<(chrono::DateTime<chrono::Local>, usize, u64)>,
    signature: Vec<(u64, u64, u64, usize, usize)>,
    last: Option<Instant>,
}
impl Timeline {
    fn refresh(&mut self, panes: &[Pane]) {
        self.signature = panes
            .iter()
            .map(|p| {
                (
                    p.id,
                    p.generation,
                    p.total,
                    p.rows.len(),
                    p.trigger.hits.len(),
                )
            })
            .collect();
        self.order.clear();
        for (i, p) in panes.iter().enumerate() {
            if self.disabled.contains(&p.id) {
                continue;
            }
            for packet in &p.rows {
                if (self.dir == 0 || (self.dir == 1) == packet.rx)
                    && (!self.only_hits || p.trigger.hits.binary_search(&packet.id).is_ok())
                {
                    self.order.push((packet.time, i, packet.id));
                }
            }
        }
        self.order
            .sort_unstable_by_key(|&(time, i, id)| (time, panes[i].id, id));
        self.last = Some(Instant::now());
    }
}
impl Studio {
    pub(super) fn timeline_window(&mut self, ctx: &Context) {
        let t = &mut self.timeline;
        if !t.open {
            return;
        }
        let panes = &self.panes;
        let mut show = None;
        let mut opened = true;
        Window::new("统一时间轴")
            .id(Id::new("timeline"))
            .open(&mut opened)
            .collapsible(false)
            .default_pos(ctx.screen_rect().center() - vec2(438., 251.))
            .default_size(vec2(875., 455.))
            .min_width(520.)
            .resizable(true)
            .show(ctx, |ui| {
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("会话");
                    for p in panes.iter().filter(|p| p.d.cfg.mode != 5) {
                        let mut on = !t.disabled.contains(&p.id);
                        let name = p.record.clone().unwrap_or_else(|| {
                            if !p.d.n.port.is_empty() {
                                p.d.n.port.clone()
                            } else {
                                p.d.n.title()
                            }
                        });
                        if ui
                            .checkbox(
                                &mut on,
                                format!("#{} {}", p.id, name.chars().take(15).collect::<String>()),
                            )
                            .on_hover_text(name)
                            .changed()
                        {
                            if on {
                                t.disabled.remove(&p.id);
                            } else {
                                t.disabled.insert(p.id);
                            }
                            changed = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in ["全部", "RX", "TX"].iter().enumerate() {
                        changed |= ui.selectable_value(&mut t.dir, i, *name).changed();
                    }
                    changed |= ui.checkbox(&mut t.only_hits, "仅触发").changed();
                    ui.checkbox(&mut t.follow, "跟随");
                    ui.weak("按原始时间戳合并 · 双击查看字节");
                });
                let stale = t.signature.len() != panes.len()
                    || t.signature
                        .iter()
                        .zip(panes)
                        .any(|(&(id, g, ..), p)| id != p.id || g != p.generation);
                if stale
                    || changed
                    || (!panes.iter().any(|p| p.running || p.replay.playing)
                        || t.last
                            .is_none_or(|x| x.elapsed() >= Duration::from_millis(200)))
                        && t.signature
                            .iter()
                            .zip(panes)
                            .any(|(&(_, _, total, len, h), p)| {
                                total != p.total || len != p.rows.len() || h != p.trigger.hits.len()
                            })
                {
                    t.refresh(panes);
                }
                if panes.iter().any(|p| p.running || p.replay.playing) {
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
                ui.separator();
                if t.order.is_empty() {
                    ui.weak("暂无符合条件的报文。请选择有报文的会话，或打开 JSONL 记录。");
                    return;
                }
                ui.label(format!(
                    "共 {} 条    ·    时间差按相邻可见报文计算    ·    橙色标记表示命中触发条件",
                    t.order.len()
                ));
                ui.spacing_mut().item_spacing.y = 0.;
                let (head, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::hover());
                fill(ui, head, 3, BG);
                for (dx, label) in [
                    (0., "时间"),
                    (148., "Δt (ms)"),
                    (240., "会话 · 序号"),
                    (346., "方向"),
                    (380., "长度"),
                    (449., "数据 HEX"),
                ] {
                    text(ui, head.left() + 7. + dx, head.center().y, label, 12., DIM);
                }
                ScrollArea::both()
                    .id_salt("timeline-rows")
                    .auto_shrink([false, false])
                    .stick_to_bottom(t.follow)
                    .show_rows(ui, 25., t.order.len(), |ui, range| {
                        for j in range {
                            let (time, i, id) = t.order[j];
                            let pane = &panes[i];
                            let Some(row) = pane
                                .rows
                                .front()
                                .and_then(|p| id.checked_sub(p.id))
                                .and_then(|k| pane.rows.get(k as usize))
                            else {
                                continue;
                            };
                            let hit = pane.trigger.hits.binary_search(&id).is_ok();
                            let (rect, res) = ui.allocate_exact_size(
                                vec2(ui.available_width().max(865.), 25.),
                                Sense::click(),
                            );
                            fill(
                                ui,
                                rect,
                                0,
                                merged_row(row.rx, j % 2 == 1, res.hovered(), false),
                            );
                            let x = rect.left() + 7.;
                            let y = rect.center().y;
                            if hit {
                                fill(ui, r(rect.left(), rect.top(), 4., 25.), 0, c(0xe29b25));
                            }
                            mono(ui, x, y, time.format("%m-%d %H:%M:%S%.3f"), 12., TEXT);
                            if j > 0 {
                                let dt = (time - t.order[j - 1].0).num_microseconds().unwrap_or(0)
                                    as f64
                                    / 1000.;
                                mono(
                                    ui,
                                    x + 148.,
                                    y,
                                    if dt > 999999. {
                                        format!("+{:.1}s", dt / 1000.)
                                    } else {
                                        format!("+{dt:.3}")
                                    },
                                    12.,
                                    DIM,
                                );
                            }
                            mono(ui, x + 240., y, format!("#{} · {}", pane.id, id), 12., TEXT);
                            mono(
                                ui,
                                x + 346.,
                                y,
                                if row.rx { "RX" } else { "TX" },
                                13.,
                                if row.rx { TEAL } else { BLUE },
                            );
                            mono(ui, x + 378., y, format!("{} B", row.data.len()), 12., DIM);
                            mono(
                                ui,
                                x + 449.,
                                y,
                                hex(&row.data[..row.data.len().min(16)]),
                                13.,
                                TEXT,
                            );
                            if res.double_clicked() {
                                show = Some((i, row.clone()));
                            }
                            res.on_hover_text(format!(
                                "{}  ·  {}  {}",
                                row.source,
                                time.format("%F %T%.6f"),
                                if hit { "条件命中" } else { "" }
                            ));
                        }
                    });
            });
        t.open = opened;
        if let Some((i, p)) = show {
            self.panes[i].inspect = Some(p);
        }
    }
}

#[test]
fn stable_merge_with_filters() {
    let mut a = Pane::new(8, Draft::new(demo_source()));
    let mut b = Pane::new(3, Draft::new(demo_source()));
    let first = Packet::new("a", true, vec![3]);
    let mut other = first.clone();
    other.rx = false;
    let mut later = first.clone();
    later.time += chrono::Duration::milliseconds(1);
    a.push(first, "");
    a.push(later, "");
    b.push(other, "");
    let panes = [a, b];
    let mut t = Timeline::default();
    t.refresh(&panes);
    assert_eq!(t.order.iter().map(|x| x.1).collect::<Vec<_>>(), [1, 0, 0]);
    t.dir = 1;
    t.refresh(&panes);
    assert_eq!(t.order.len(), 2);
    t.disabled.insert(8);
    t.refresh(&panes);
    assert!(t.order.is_empty());
}
