//! Shared device simulator and deterministic test runner for both UI and offline CLI.
pub mod codec;
mod exchange;
use anyhow::{Context, Result, ensure};
use codec::Expression;
pub use exchange::{export_table, import_table, load_suite, run_cli, save_report, save_suite};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub request: String,
    pub response: String,
    pub delay_ms: u64,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            name: "温度传感器".into(),
            request: r"TEMP?\r\n".into(),
            response: r"TEMP={temp}\r\n".into(),
            delay_ms: 30,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Step {
    pub group: String,
    pub name: String,
    pub send: String,
    pub expect: String,
    pub timeout_ms: u64,
    pub retries: u32,
    pub wait_ms: u64,
    pub range: Option<[f64; 2]>,
}
impl Default for Step {
    fn default() -> Self {
        Self {
            group: "常用".into(),
            name: "读取温度".into(),
            send: r"TEMP?\r\n".into(),
            expect: r"TEMP=[?? ?? 2E ??]\r\n".into(),
            timeout_ms: 500,
            retries: 0,
            wait_ms: 100,
            range: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub rules: Vec<Rule>,
    pub steps: Vec<Step>,
    pub rounds: u32,
    pub stop_on_failure: bool,
}
impl Default for Suite {
    fn default() -> Self {
        Self {
            rules: vec![
                Rule::default(),
                Rule {
                    name: "回显".into(),
                    request: r"PING\r\n".into(),
                    response: r"PONG\r\n".into(),
                    delay_ms: 10,
                },
                Rule {
                    name: "Modbus 温度寄存器".into(),
                    request: "[01 03 00 00 00 01 84 0A]".into(),
                    response: "[01 03 02 00 FA]{crc16}".into(),
                    delay_ms: 25,
                },
            ],
            steps: vec![
                Step {
                    range: Some([22., 28.]),
                    ..Step::default()
                },
                Step {
                    name: "连通性".into(),
                    send: r"PING\r\n".into(),
                    expect: r"PONG\r\n".into(),
                    ..Step::default()
                },
                Step {
                    name: "读取寄存器".into(),
                    group: "Modbus RTU".into(),
                    send: "[01 03 00 00 00 01]{crc16}".into(),
                    expect: "[01 03 02 00 FA 38 07]".into(),
                    ..Step::default()
                },
            ],
            rounds: 1,
            stop_on_failure: true,
        }
    }
}
pub const MAX_STEPS: usize = 512;
const MAX_RESULTS: usize = 10000;
const MAX_WAIT: u64 = 60000;
const MAX_PENDING: usize = 128;
impl Suite {
    pub fn validate(&self) -> Result<()> {
        Device::new(&self.rules)?;
        Runner::new(self, 0)?;
        Ok(())
    }
}
struct CompiledRule {
    pattern: Expression,
    response: Expression,
    delay: u64,
}
pub struct Device {
    rules: Vec<CompiledRule>,
    backlog: Vec<u8>,
    pending: VecDeque<(u64, Vec<u8>)>,
    pub hits: u64,
    longest: usize,
}
impl Device {
    pub fn new(rules: &[Rule]) -> Result<Self> {
        ensure!(rules.len() <= 64, "应答规则不能超过 64 条");
        let mut compiled = vec![];
        let mut longest = 1;
        for (i, r) in rules.iter().enumerate() {
            let validate = || -> Result<CompiledRule> {
                ensure!(
                    !r.name.trim().is_empty() && r.name.len() <= 128,
                    "规则名称无效"
                );
                ensure!(r.delay_ms <= MAX_WAIT, "延迟超出 0–60000 ms");
                let pattern = Expression::parse(&r.request, true, false)?;
                ensure!(pattern.len() <= 512, "请求模式超过 512 字节");
                let response = Expression::parse(&r.response, false, true)?;
                response.render(1, &vec![0; pattern.len()])?;
                Ok(CompiledRule {
                    pattern,
                    response,
                    delay: r.delay_ms,
                })
            };
            let rule = validate().with_context(|| format!("规则 #{} · {}", i + 1, r.name))?;
            longest = longest.max(rule.pattern.len());
            compiled.push(rule);
        }
        Ok(Self {
            rules: compiled,
            backlog: vec![],
            pending: VecDeque::new(),
            hits: 0,
            longest,
        })
    }
    pub fn feed(&mut self, now: u64, data: &[u8]) -> Result<()> {
        if self.rules.is_empty() {
            return Ok(());
        }
        for &byte in data {
            self.backlog.push(byte);
            for rule in &self.rules {
                let Some(at) = self.backlog.len().checked_sub(rule.pattern.len()) else {
                    continue;
                };
                let request = &self.backlog[at..];
                if rule.pattern.matches(request) {
                    ensure!(
                        self.pending.len() < MAX_PENDING,
                        "应答队列已满，请降低输入速率或缩短延迟"
                    );
                    self.hits += 1;
                    let bytes = rule.response.render(self.hits, request)?;
                    let due = now.saturating_add(rule.delay);
                    let pos = self.pending.partition_point(|p| p.0 <= due);
                    self.pending.insert(pos, (due, bytes));
                    self.backlog.clear();
                    break;
                }
            }
            if self.backlog.len() >= self.longest * 2 {
                self.backlog.drain(..self.longest);
            }
        }
        Ok(())
    }
    pub fn poll(&mut self, now: u64) -> Option<Vec<u8>> {
        if self.pending.front()?.0 > now {
            return None;
        }
        self.pending.pop_front().map(|p| p.1)
    }
}

#[derive(Serialize, Debug)]
pub struct Outcome {
    pub round: u32,
    pub step: usize,
    pub name: String,
    pub passed: bool,
    pub attempts: u32,
    pub elapsed_ms: u64,
    pub sent: String,
    pub expected: String,
    pub received: String,
    pub note: String,
}
#[derive(Default, Serialize)]
pub struct Report {
    pub target: String,
    pub started: String,
    pub planned: usize,
    pub passed: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub results: Vec<Outcome>,
}
impl Report {
    pub fn success(&self) -> bool {
        !self.cancelled && self.planned > 0 && self.passed == self.planned
    }
}
struct Check {
    send: Expression,
    expect: Option<Expression>,
    step: Step,
}
impl Check {
    fn compile(step: &Step) -> Result<Self> {
        ensure!(
            !step.name.trim().is_empty() && step.name.len() <= 128 && step.group.len() <= 128,
            "指令名称或分组无效"
        );
        ensure!(
            (10..=MAX_WAIT).contains(&step.timeout_ms)
                && step.wait_ms <= MAX_WAIT
                && step.retries <= 10,
            "超时为 10–60000 ms，间隔为 0–60000 ms，重试最多 10 次"
        );
        let send = Expression::parse(&step.send, false, false)?;
        send.render(1, &[])?;
        let expect = if step.expect.is_empty() {
            None
        } else {
            Some(Expression::parse(&step.expect, true, false)?)
        };
        if let Some([lo, hi]) = step.range {
            ensure!(
                expect.is_some() && lo.is_finite() && hi.is_finite() && lo <= hi,
                "数值范围无效，须提供期望模式及升序上下限"
            );
        }
        Ok(Self {
            send,
            expect,
            step: step.clone(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Ready(u64),
    Writing(u64),
    Waiting(u64),
    Done,
}
pub struct Runner {
    checks: Vec<Check>,
    fail_fast: bool,
    state: State,
    attempts: u32,
    start: u64,
    sent: Vec<u8>,
    received: Vec<u8>,
    pub report: Report,
}

fn sample_number(frame: &[u8]) -> Option<f64> {
    let text = std::str::from_utf8(frame).ok()?;
    text.split(|c: char| !c.is_ascii_digit() && !matches!(c, '+' | '-' | '.'))
        .find_map(|v| v.parse::<f64>().ok().filter(|x| x.is_finite()))
}
fn brief(bytes: &[u8]) -> String {
    let n = bytes.len().min(128);
    let mut value = crate::capture::hex(&bytes[..n]);
    if bytes.len() > n {
        value.push_str(" …");
    }
    value
}
impl Runner {
    pub fn new(suite: &Suite, now: u64) -> Result<Self> {
        ensure!(
            (1..=MAX_STEPS).contains(&suite.steps.len()),
            "测试需要 1–512 条指令"
        );
        let planned = suite.steps.len() * suite.rounds as usize;
        ensure!(
            (1..=MAX_RESULTS).contains(&planned),
            "指令数乘以轮数需在 1–10000 之间"
        );
        let mut checks = vec![];
        for (i, s) in suite.steps.iter().enumerate() {
            checks
                .push(Check::compile(s).with_context(|| format!("指令 #{} · {}", i + 1, s.name))?);
        }
        Ok(Self {
            checks,
            fail_fast: suite.stop_on_failure,
            state: State::Ready(now),
            attempts: 0,
            start: now,
            sent: vec![],
            received: vec![],
            report: Report {
                planned,
                started: chrono::Local::now().to_rfc3339(),
                ..Default::default()
            },
        })
    }
    fn current(&self) -> &Check {
        &self.checks[self.report.results.len() % self.checks.len()]
    }
    pub fn done(&self) -> bool {
        self.state == State::Done
    }
    pub fn cancel(&mut self) {
        if !self.done() {
            self.report.cancelled = true;
            self.state = State::Done;
        }
    }
    pub fn poll(&mut self, now: u64) -> Result<Option<Vec<u8>>> {
        match self.state {
            State::Ready(when) if now >= when => {
                if self.attempts == 0 {
                    self.start = now
                }
                self.attempts += 1;
                self.received.clear();
                self.sent = self
                    .current()
                    .send
                    .render(self.report.results.len() as u64 + 1, &[])?;
                self.state = State::Writing(now + MAX_WAIT);
                Ok(Some(self.sent.clone()))
            }
            State::Writing(deadline) if now >= deadline => {
                self.finish(now, false, "写入未确认，测试终止".into());
                self.state = State::Done;
                Ok(None)
            }
            State::Waiting(deadline) if now >= deadline => {
                if self.attempts <= self.current().step.retries {
                    self.state = State::Ready(now + self.current().step.wait_ms);
                } else {
                    self.finish(now, false, "超时或应答不匹配".into())
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }
    // Wait for the actual write acknowledgement, not just a successful enqueue.
    pub fn written(&mut self, now: u64, data: &[u8]) {
        if !matches!(self.state, State::Writing(_)) || self.sent != data {
            return;
        }
        if self.current().expect.is_some() {
            self.state = State::Waiting(now + self.current().step.timeout_ms)
        } else {
            self.finish(now, true, "已写入（未断言接收）".into())
        }
    }
    pub fn receive(&mut self, now: u64, data: &[u8]) {
        let State::Waiting(deadline) = self.state else {
            return;
        };
        if now > deadline {
            return;
        }
        let i = self.report.results.len() % self.checks.len();
        let check = &self.checks[i];
        let Some(pattern) = &check.expect else { return };
        let from = self.received.len().saturating_sub(pattern.len() - 1);
        self.received.extend_from_slice(data);
        if let Some(bytes) = self.received[from..]
            .windows(pattern.len())
            .find(|b| pattern.matches(b))
        {
            let (pass, note) = if let Some([lo, hi]) = check.step.range {
                match sample_number(bytes) {
                    Some(x) => (
                        (lo..=hi).contains(&x),
                        format!("读数 {x}，范围 {lo} – {hi}"),
                    ),
                    None => (false, "未找到 ASCII 数值".into()),
                }
            } else {
                (true, "匹配".into())
            };
            self.received = bytes.to_vec();
            self.finish(now, pass, note);
        } else if self.received.len() > 8192 {
            self.received.drain(..self.received.len() - 4096);
        }
    }
    fn finish(&mut self, now: u64, passed: bool, note: String) {
        let index = self.report.results.len();
        let step = &self.current().step;
        let next = now + step.wait_ms;
        let row = Outcome {
            round: (index / self.checks.len() + 1) as u32,
            step: index % self.checks.len() + 1,
            name: step.name.clone(),
            passed,
            attempts: self.attempts,
            elapsed_ms: now.saturating_sub(self.start),
            sent: brief(&self.sent),
            expected: step.expect.chars().take(384).collect(),
            received: brief(&self.received),
            note,
        };
        self.report.results.push(row);
        if passed {
            self.report.passed += 1
        } else {
            self.report.failed += 1
        }
        self.attempts = 0;
        self.state = if (!passed && self.fail_fast) || index + 1 >= self.report.planned {
            State::Done
        } else {
            State::Ready(next)
        }
    }
}

// A virtual clock makes unattended tests deterministic, including retries and delays.
pub fn run_offline(suite: &Suite) -> Result<Report> {
    let mut device = Device::new(&suite.rules)?;
    let mut runner = Runner::new(suite, 0)?;
    runner.report.target = "TraceDesk · 内存模拟器".into();
    let mut now = 0;
    while !runner.done() {
        while let Some(data) = device.poll(now) {
            runner.receive(now, &data)
        }
        if let Some(bytes) = runner.poll(now)? {
            runner.written(now, &bytes);
            device.feed(now, &bytes)?;
        }
        let next = match runner.state {
            State::Done => break,
            State::Writing(t) | State::Ready(t) | State::Waiting(t) => t,
        };
        now = device
            .pending
            .front()
            .map_or(next, |v| v.0.min(next))
            .max(now);
    }
    Ok(runner.report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_sensor_and_rtu() {
        let suite = Suite {
            rounds: 65,
            ..Default::default()
        };
        let r = run_offline(&suite).unwrap();
        assert!(r.success(), "{:?}", r.results.last());
        assert_eq!(r.passed, 195);
        assert_eq!(r.results[0].elapsed_ms, 30);
    }
    #[test]
    fn split_and_coalesced_requests() {
        let mut dev = Device::new(&[Rule {
            request: "[5A ??]".into(),
            response: "{echo}{seq}".into(),
            delay_ms: 10,
            ..Default::default()
        }])
        .unwrap();
        dev.feed(1, b"noiseZ").unwrap();
        dev.feed(5, b"AZB").unwrap();
        assert!(dev.poll(14).is_none());
        assert_eq!(dev.poll(15).unwrap(), b"ZA1");
        assert_eq!(dev.poll(15).unwrap(), b"ZB2");
        assert_eq!(dev.hits, 2);
    }
    #[test]
    fn assertion_and_retry() {
        let mut s = Suite::default();
        s.steps[0].range = Some([0., 1.]);
        let r = run_offline(&s).unwrap();
        assert!(!r.success());
        assert_eq!(r.results.len(), 1);
        s.stop_on_failure = false;
        s.rules.remove(0);
        s.steps[0].retries = 2;
        let r = run_offline(&s).unwrap();
        assert_eq!(r.failed, 1);
        assert_eq!(r.passed, 2);
        assert_eq!(r.results[0].attempts, 3);
        assert_eq!(r.results[0].elapsed_ms, 1700);
    }
    #[test]
    fn waits_for_write_and_accepts_split_rx() {
        let mut run = Runner::new(&Suite::default(), 0).unwrap();
        let out = run.poll(0).unwrap().unwrap();
        run.receive(1, b"TEMP=99.1\r\n");
        run.written(30, &out);
        run.receive(40, b"TEMP=24");
        run.receive(42, b".5\r\nmore");
        assert_eq!(run.report.passed, 1);
        run.cancel();
        assert!(run.poll(500).unwrap().is_none() && run.report.cancelled);
    }
}
