use super::*;
use std::sync::Mutex;

#[derive(Clone, Default)]
pub struct Traffic(Arc<Mutex<Totals>>);

#[derive(Clone, Default)]
pub struct Totals {
    pub bytes: [u64; 2],
    pub packets: [u64; 2],
    pub peaks: [u64; 2],
    pub max_len: [u32; 2],
    pub delays: [u64; 6],
    pub delay_us: u64,
    recent: [[u64; 2]; 10],
    tick: Option<i64>,
    sent: Option<i64>,
    source: String,
}
impl Totals {
    // Circular 100 ms buckets keep memory bounded regardless of run length.
    fn roll(&mut self, tick: i64) {
        if let Some(last) = self.tick {
            let distance = tick - last;
            if !(0..10).contains(&distance) {
                self.recent = [[0; 2]; 10];
            } else {
                for t in last + 1..=tick {
                    self.recent[t.rem_euclid(10) as usize] = [0, 0]
                }
            }
        }
        self.tick = Some(tick);
    }
    pub fn rate(&self) -> [u64; 2] {
        std::array::from_fn(|dir| self.recent.iter().map(|v| v[dir]).sum())
    }
    fn accept(&mut self, p: &Packet) {
        let i = usize::from(!p.rx);
        let at = p.time.timestamp_micros();
        let tick = at.div_euclid(100000);
        self.roll(tick);
        self.packets[i] += 1;
        self.bytes[i] += p.len as u64;
        self.max_len[i] = self.max_len[i].max(p.len);
        self.recent[tick.rem_euclid(10) as usize][i] += p.len as u64;
        self.peaks[i] = self.peaks[i].max(self.rate()[i]);
        if p.lost != 0 || p.skipped != 0 {
            self.sent = None;
        }
        if !p.rx {
            self.sent = Some(at);
            self.source.clone_from(&p.source);
        } else if self.source == p.source
            && let Some(start) = self.sent.take()
            && let Ok(dt) = u64::try_from(at - start)
        {
            let bin = [1000, 5000, 20000, 100000, 500000].partition_point(|&x| x <= dt);
            self.delays[bin] += 1;
            self.delay_us = self.delay_us.saturating_add(dt);
        }
    }
}
impl Traffic {
    pub fn observe(&self, p: &Packet) {
        self.0.lock().unwrap().accept(p)
    }
    pub fn snapshot(&self, now: Option<chrono::DateTime<chrono::Local>>) -> Totals {
        let mut out = self.0.lock().unwrap().clone();
        if let Some(t) = now {
            let tick = t.timestamp_micros().div_euclid(100000);
            if out.tick.is_some_and(|n| tick > n) {
                out.roll(tick)
            }
        }
        out
    }
    pub fn pause(&self) {
        let mut stats = self.0.lock().unwrap();
        stats.sent = None;
        stats.recent = Default::default();
        stats.tick = None;
    }
    pub fn clear(&self) {
        *self.0.lock().unwrap() = Totals::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latency_bins_and_one_second_window() {
        let stats = Traffic::default();
        let mut tx = Packet::new("COM", false, vec![0; 12]);
        let mut rx = Packet::new("COM", true, vec![0; 22]);
        for delta in [0, 1000, 5000, 20000, 100000, 500000] {
            stats.observe(&tx);
            rx.time = tx.time + chrono::Duration::microseconds(delta);
            stats.observe(&rx);
            stats.observe(&rx);
            tx.time = rx.time;
        }
        let s = stats.snapshot(None);
        assert_eq!(s.delays, [1; 6]);
        assert_eq!(s.rate(), [264, 72]);
        assert_eq!(s.peaks, s.rate());
        assert_eq!(s.packets, [12, 6]);
        assert_eq!(
            stats
                .snapshot(Some(tx.time + chrono::Duration::seconds(1)))
                .rate(),
            [0, 0]
        );
        stats.observe(&tx);
        stats.pause();
        stats.observe(&rx);
        assert_eq!(stats.snapshot(None).delays, [1; 6]);
        stats.clear();
        assert_eq!(stats.snapshot(None).bytes, [0, 0]);
    }
}
