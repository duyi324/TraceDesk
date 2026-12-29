use super::*;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Default)]
pub(super) struct Tools {
    pub open: bool,
    message: String,
}
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    side: bool,
    details: bool,
    mode: usize,
    x: Vec<f32>,
    y: Vec<f32>,
    sessions: Vec<SessionSpec>,
}
#[derive(Serialize, Deserialize)]
struct SessionSpec {
    id: String,
    name: String,
    peer: String,
    port: String,
    hw: String,
    draft: Draft,
    follow: bool,
    #[serde(default)]
    split: bool,
    delta: bool,
    reconnect: bool,
    frame: Option<[f32; 4]>,
}
impl Pane {
    pub(super) fn same_device(&self, n: &Node) -> bool {
        let old = &self.d.n;
        old.id == n.id
            && old.peer == n.peer
            && old.hw == n.hw
            && (old.peer.is_empty() || old.port == n.port)
    }
    pub(super) fn refresh_target(&mut self, tree: &Tree) -> bool {
        if self.d.cfg.mode == 3 {
            return true;
        }
        let Some(n) = tree.live(&self.d.n.id) else {
            return false;
        };
        if !self.same_device(n) || (self.d.cfg.mode == 0 && self.d.n.port != n.port) {
            return false;
        }
        if matches!(self.d.cfg.mode, 1 | 2)
            && (n.channel.is_empty() || n.tap() != self.d.cfg.mode || (self.waiting && n.legacy))
        {
            return false;
        }
        self.d.n = n.clone();
        self.d.sync();
        true
    }
    pub(super) fn disconnected(&mut self) {
        let resume = self.reconnect && matches!(self.d.cfg.mode, 1 | 2) && !self.d.n.legacy;
        self.stop();
        self.waiting = resume;
    }
}
impl Studio {
    fn snapshot(&self) -> Saved {
        let sessions = self
            .panes
            .iter()
            .filter(|p| {
                !p.lab.offline && p.record.is_none() && !(p.d.n.id == DEMO && p.d.cfg.mode != 3)
            })
            .map(|p| {
                let mut draft = p.d.clone();
                draft.modules.retain(|&m| m < views::VISUALS);
                draft.cfg.name.clear();
                let n = &draft.n;
                SessionSpec {
                    id: n.id.clone(),
                    name: n.name.clone(),
                    peer: n.peer.clone(),
                    port: n.port.clone(),
                    hw: n.hw.clone(),
                    draft,
                    follow: p.follow,
                    split: p.split,
                    delta: p.delta,
                    reconnect: p.reconnect,
                    frame: self
                        .layout
                        .frames
                        .get(&p.id)
                        .map(|r| [r.left(), r.top(), r.width(), r.height()]),
                }
            })
            .collect();
        Saved {
            version: 1,
            side: self.side,
            details: self.details,
            mode: self.layout.mode,
            x: self.layout.x.clone(),
            y: self.layout.y.clone(),
            sessions,
        }
    }
    fn restore(&mut self, s: Saved) -> Result<()> {
        ensure!(self.panes.is_empty(), "请先关闭现有会话，避免丢失报文");
        ensure!(
            s.version == 1 && s.mode <= 3 && s.sessions.len() <= 128,
            "不支持的工作区格式或会话数量"
        );
        let mut layout = layout::LayoutState {
            mode: s.mode,
            ..Default::default()
        };
        for v in [&s.x, &s.y] {
            ensure!(
                v.is_empty()
                    || (v.len() <= 129
                        && v.first() == Some(&0.)
                        && v.last() == Some(&1.)
                        && v.windows(2).all(|w| w[0] <= w[1])),
                "无效分隔位置"
            );
        }
        layout.x = s.x;
        layout.y = s.y;
        let mut panes = vec![];
        for spec in s.sessions {
            let mut d = spec.draft;
            d.rule.parse()?;
            let c = &d.cfg;
            ensure!(
                c.mode <= 5
                    && c.bits < 4
                    && c.parity < 3
                    && c.flow < 3
                    && c.stop < 2
                    && d.dir < 3
                    && d.capture_dir < 3
                    && d.view < views::VISUALS
                    && d.modules.iter().all(|&m| m < views::VISUALS)
                    && d.decoder.valid()
                    && !spec.id.is_empty()
                    && (c.mode == 3) == (spec.id == DEMO)
                    && d.protocol.validate().is_ok(),
                "工作区中有无效会话或协议"
            );
            d.n = Node {
                id: spec.id,
                name: spec.name,
                peer: spec.peer,
                port: spec.port,
                hw: spec.hw,
                ..Default::default()
            };
            d.sync();
            let id = self.next + panes.len() as u64 + 1;
            let mut p = Pane::new(id, d);
            p.follow = spec.follow;
            p.split = spec.split && p.d.dir == 0;
            p.delta = spec.delta;
            p.reconnect = spec.reconnect;
            if !p.refresh_target(&self.tree) {
                p.error = "原设备未就绪，请连接后手动启动".into();
            }
            if let Some([x, y, w, h]) = spec.frame {
                ensure!(
                    [x, y, w, h].iter().all(|n| n.abs() <= 100000.) && w > 0. && h > 0.,
                    "窗口位置无效"
                );
                layout.frames.insert(id, r(x, y, w, h));
            }
            panes.push(p);
        }
        self.next += panes.len() as u64;
        self.panes = panes;
        self.layout = layout;
        self.side = s.side;
        self.details = s.details;
        Ok(())
    }
    fn choose_workspace(&mut self, save: bool) -> Result<String> {
        let picker = rfd::FileDialog::new().add_filter("TraceDesk 工作区", &["json"]);
        if save {
            if let Some(path) = picker.set_file_name("TraceDesk.workspace.json").save_file() {
                let data = serde_json::to_vec_pretty(&self.snapshot())?;
                ensure!(
                    data.len() <= 4194304 && self.panes.len() <= 128,
                    "工作区超过 4 MiB 或 128 个会话"
                );
                fs::write(&path, data)?;
                return Ok(format!("已保存到 {}", path.display()));
            }
        } else if let Some(path) = picker.pick_file() {
            ensure!(fs::metadata(&path)?.len() <= 4194304, "工作区文件太大");
            self.restore(serde_json::from_slice(&fs::read(path)?)?)?;
            return Ok(format!("已恢复 {} 个会话，请按需启动。", self.panes.len()));
        }
        Ok(String::new())
    }
    pub(super) fn workspace_dialog(&mut self, ctx: &Context) {
        if self.workspace.open {
            let mut close = false;
            let pop=dialog("workspace").show(ctx,|ui|{
                ui.set_width(432.);ui.heading("工作区");
                ui.label("保存设备、布局、视图、过滤条件、串口参数和协议。离线记录、报文、录制任务和定时发送不随工作区保存。");
                ui.label("打开前请先关闭当前会话。恢复后需手动启动。");
                ui.add_space(8.);
                ui.horizontal(|ui|{
                    for (save,title,enabled) in [(true,"保存为…",!self.panes.is_empty()),(false,"打开…",self.panes.is_empty())]{
                        if ui.add_enabled(enabled,Button::new(title)).clicked(){
                            self.workspace.message=self.choose_workspace(save).unwrap_or_else(|e|e.to_string());
                        }
                    }
                    close=ui.button("关闭").clicked();
                });
                ui.label(&self.workspace.message);
            });
            if close || pop.should_close() {
                self.workspace.open = false;
                self.workspace.message.clear();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn port() -> Node {
        Node {
            id: "pair/11".into(),
            port: "COM11".into(),
            peer: "COM12".into(),
            channel: "TracePairTap11".into(),
            ..Default::default()
        }
    }
    #[test]
    fn reconnect_only_same_identity() {
        let mut p = Pane::new(1, Draft::new(port()));
        let mut t = Tree::default();
        p.running = true;
        p.sample(&t);
        assert!(!p.running && p.waiting);
        let mut other = port();
        other.peer = "COM25".into();
        t.rows = vec![other];
        assert!(!p.refresh_target(&t));
        t.rows = vec![port()];
        t.rows[0].id = "another".into();
        assert!(!p.refresh_target(&t));
        t.rows = vec![port()];
        t.rows[0].legacy = true;
        assert!(!p.refresh_target(&t));
        t.rows = vec![port()];
        t.rows[0].channel = "new-channel".into();
        assert!(p.refresh_target(&t));
        assert_eq!(p.d.cfg.name, "new-channel");
        p.stop();
        assert!(!p.waiting);
        p.d.cfg.mode = 0;
        p.disconnected();
        assert!(!p.waiting);
        p.d.cfg.mode = 2;
        p.reconnect = false;
        p.disconnected();
        assert!(!p.waiting);
    }
    #[test]
    fn saved_workspace_is_inert_and_rebinds() {
        let ctx = Context::default();
        let mut app = Studio::new(&ctx, None);
        let mut p = Pane::new(4, Draft::new(port()));
        p.d.modules.push(views::VISUALS);
        p.d.folder = Some(PathBuf::from("should-not-save"));
        p.d.q = "AB CD".into();
        p.delta = true;
        p.running = true;
        p.push(demo(2), "");
        app.layout.mode = 3;
        app.layout.frames.insert(4, r(300., 100., 420., 240.));
        app.panes.push(p);
        let json = serde_json::to_string(&app.snapshot()).unwrap();
        assert!(!json.contains("should-not-save") && !json.contains("TracePairTap11"));
        assert!(app.restore(serde_json::from_str(&json).unwrap()).is_err());
        app.panes.clear();
        let mut invalid: Saved = serde_json::from_str(&json).unwrap();
        invalid.sessions[0].draft.view = 100;
        assert!(app.restore(invalid).is_err());
        assert!(app.panes.is_empty());
        app.tree.rows.push(port());
        app.restore(serde_json::from_str(&json).unwrap()).unwrap();
        let restored = &app.panes[0];
        assert!(!restored.running && !restored.waiting && restored.worker.is_none());
        assert!(
            restored.delta
                && restored.rows.is_empty()
                && !restored.d.modules.contains(&views::VISUALS)
        );
        assert_eq!(restored.d.cfg.name, "TracePairTap11");
        assert_eq!(restored.d.q, "AB CD");
        assert_eq!(app.layout.frames[&restored.id], r(300., 100., 420., 240.));
    }
}
