use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    os::windows::io::FromRawHandle,
    path::Path,
    ptr::null_mut,
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::*};

pub const MODES: [&str; 4] = ["串口直连", "串口监控", "USB 监控", "演示数据"];
pub const MAX: usize = 10000;
pub fn checksum(data: &[u8], poly: u16) -> u16 {
    let mut value = 0xffff;
    for b in data {
        value ^= *b as u16;
        for _ in 0..8 {
            value = (value >> 1) ^ if value & 1 == 1 { poly } else { 0 }
        }
    }
    value
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub mode: usize,
    pub name: String,
    pub baud: String,
    pub bits: usize,
    pub parity: usize,
    pub stop: usize,
    pub flow: usize,
    pub dtr: Option<bool>,
    pub rts: Option<bool>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            mode: 0,
            name: String::new(),
            baud: "115200".into(),
            bits: 3,
            parity: 0,
            stop: 0,
            flow: 0,
            dtr: None,
            rts: None,
        }
    }
}
fn names() -> Vec<String> {
    let mut buf = vec![0u16; 262144];
    let n = unsafe { QueryDosDeviceW(std::ptr::null(), buf.as_mut_ptr(), buf.len() as u32) };
    buf[..n as usize]
        .split(|c| *c == 0)
        .filter(|x| !x.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}
pub fn devices(mode: usize) -> Vec<String> {
    if mode == 3 {
        return vec!["DEMO".into()];
    }
    let prefix = ["COM", "TraceSerial", "TraceUSB"][mode];
    let mut result: Vec<_> = names()
        .into_iter()
        .filter(|s| {
            s.strip_prefix(prefix)
                .is_some_and(|x| x.parse::<u32>().is_ok())
        })
        .collect();
    result.sort_by_key(|s| s[prefix.len()..].parse::<u32>().unwrap_or_default());
    if mode == 1 {
        result.extend(names().into_iter().filter(|s| {
            s.strip_prefix("TracePairTap")
                .is_some_and(|x| x.parse::<u32>().is_ok())
        }));
    }
    result
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn IsUserAnAdmin() -> i32;
}
pub fn elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}
pub fn hex(data: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(3 * data.len());
    for (i, b) in data.iter().enumerate() {
        if i > 0 {
            s.push(' ')
        }
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}
pub fn ascii(data: &[u8]) -> String {
    data.iter()
        .map(|&b| {
            if (32..127).contains(&b) {
                b as char
            } else {
                '.'
            }
        })
        .collect()
}
pub fn payload(text: &str, raw: bool) -> Result<Vec<u8>> {
    let data = if raw {
        let s: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        ensure!(
            s.len().is_multiple_of(2) && s.bytes().all(|b| b.is_ascii_hexdigit()),
            "HEX 需要成对的十六进制数，例如 01 03 FF"
        );
        s.as_bytes()
            .chunks_exact(2)
            .map(|v| u8::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap())
            .collect()
    } else {
        text.as_bytes().to_vec()
    };
    ensure!((1..=4096).contains(&data.len()), "请发送 1–4096 字节");
    Ok(data)
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Wire {
    id: u64,
    time: String,
    source: String,
    incoming: bool,
    length: u32,
    data: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    lost: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    skipped: u32,
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}
#[derive(Clone, Debug)]
pub struct Packet {
    pub id: u64,
    pub time: DateTime<Local>,
    pub source: String,
    pub rx: bool,
    pub len: u32,
    pub data: Vec<u8>,
    pub lost: u32,
    pub skipped: u32,
}
impl Packet {
    pub fn new(source: &str, rx: bool, data: Vec<u8>) -> Self {
        Self {
            id: 0,
            time: Local::now(),
            source: source.into(),
            rx,
            len: data.len() as u32,
            data,
            lost: 0,
            skipped: 0,
        }
    }
    pub fn matches(&self, dir: usize, q: &str) -> bool {
        if dir > 0 && (dir == 1) != self.rx {
            return false;
        }
        if q.is_empty() {
            return true;
        }
        let query = q.as_bytes();
        if self
            .source
            .as_bytes()
            .windows(query.len())
            .any(|s| s.eq_ignore_ascii_case(query))
            || self.data.windows(query.len()).any(|d| {
                d.iter().zip(query).all(|(&b, t)| {
                    let b = if (32..127).contains(&b) { b } else { b'.' };
                    b.eq_ignore_ascii_case(t)
                })
            })
        {
            return true;
        }
        if !query.iter().all(|b| b.is_ascii_hexdigit() || *b == b' ') {
            return false;
        }
        let digits = query.iter().copied().filter(|b| *b != b' ');
        let n = digits.clone().count();
        if n == 0 {
            return true;
        }
        if n > self.data.len() * 2 {
            return false;
        }
        // Match compact HEX without allocating a second hex dump for every candidate.
        let nibble = |at: usize| {
            if at.is_multiple_of(2) {
                self.data[at / 2] >> 4
            } else {
                self.data[at / 2] & 15
            }
        };
        let value = |b: u8| {
            if b.is_ascii_digit() {
                b - b'0'
            } else {
                b.to_ascii_uppercase() - b'A' + 10
            }
        };
        let first = value(digits.clone().next().unwrap());
        (0..=self.data.len() * 2 - n).any(|at| {
            nibble(at) == first
                && digits
                    .clone()
                    .enumerate()
                    .all(|(i, b)| nibble(at + i) == value(b))
        })
    }
    pub fn size(&self) -> String {
        if self.len == self.data.len() as u32 {
            self.len.to_string()
        } else {
            format!("{}/{}", self.data.len(), self.len)
        }
    }
}
pub const INLINE_BYTES: usize = 32 * 1024 * 1024;
pub fn decode_record(line: &[u8]) -> Result<Packet> {
    let w: Wire = serde_json::from_slice(line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line))?;
    let data = STANDARD.decode(&w.data)?;
    ensure!(
        data.len() <= 65535
            && data.len() <= w.length as usize
            && !w.source.is_empty()
            && w.source.len() <= 1024
            && !w.source.chars().any(char::is_control),
        "无效的记录长度或来源"
    );
    Ok(Packet {
        id: w.id,
        time: DateTime::parse_from_rfc3339(&w.time)?.with_timezone(&Local),
        source: w.source,
        rx: w.incoming,
        len: w.length,
        data,
        lost: w.lost,
        skipped: w.skipped,
    })
}
pub fn load(path: &Path) -> Result<Vec<Packet>> {
    let f = File::open(path)?;
    ensure!(
        f.metadata()?.len() <= 75_000_000,
        "请使用历史记录索引打开大文件"
    );
    let mut reader = BufReader::new(f);
    let mut result = vec![];
    let mut buf = vec![];
    let mut bytes = 0;
    while crate::archive::read_line(&mut reader, &mut buf)? != 0 {
        let p = decode_record(&buf)?;
        bytes += p.data.len();
        ensure!(
            result.len() < MAX && bytes <= INLINE_BYTES,
            "请使用历史记录索引打开大文件"
        );
        result.push(p);
    }
    Ok(result)
}
pub const FORMATS: [(&str, &str, &str); 5] = [
    ("JSONL", "jsonl", "完整记录，可在 TraceDesk 中重新打开"),
    ("CSV", "csv", "含时间、方向、来源、长度和 HEX 数据"),
    ("HEX", "txt", "每条报文一行，字节间用空格分隔"),
    ("ASCII", "txt", "每条报文一行，不可打印字节显示为点"),
    ("BIN", "bin", "按采集顺序拼接原始字节，不添加分隔符"),
];
pub fn write_json(f: &mut impl Write, p: &Packet) -> Result<()> {
    serde_json::to_writer(
        &mut *f,
        &Wire {
            id: p.id,
            time: p.time.to_rfc3339(),
            source: p.source.clone(),
            incoming: p.rx,
            length: p.len,
            data: STANDARD.encode(&p.data),
            lost: p.lost,
            skipped: p.skipped,
        },
    )?;
    writeln!(f)?;
    Ok(())
}
pub fn export_header(mut f: impl Write, format: usize) -> Result<()> {
    if format == 1 {
        writeln!(
            f,
            "\u{feff}Id,Time,Source,Direction,OriginalBytes,CapturedBytes,HEX"
        )?
    }
    Ok(())
}
pub fn export_record(mut f: impl Write, format: usize, p: &Packet) -> Result<()> {
    match format {
        0 => write_json(&mut f, p)?,
        1 => writeln!(
            f,
            "{},{},\"'{}\",{},{},{},\"{}\"",
            p.id,
            p.time.to_rfc3339(),
            p.source.replace('"', "\"\""),
            if p.rx { "RX" } else { "TX" },
            p.len,
            p.data.len(),
            hex(&p.data)
        )?,
        2 => writeln!(f, "{}", hex(&p.data))?,
        3 => writeln!(f, "{}", ascii(&p.data))?,
        4 => f.write_all(&p.data)?,
        _ => bail!("未知的导出格式"),
    }
    Ok(())
}
pub fn save<'a>(
    path: &Path,
    format: usize,
    records: impl Iterator<Item = &'a Packet>,
) -> Result<()> {
    let mut f = BufWriter::new(File::create(path)?);
    export_header(&mut f, format)?;
    for p in records {
        export_record(&mut f, format, p)?
    }
    f.flush()?;
    Ok(())
}
const FRAME: usize = 4120;
fn decode(name: &str, b: &[u8], seq: &mut u32) -> Result<Packet> {
    ensure!(b.len() == FRAME, "无效的驱动记录");
    let field = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let (n, len, used, rx) = (field(8), field(12), field(16), field(20));
    ensure!(
        used <= 4096 && used <= len && rx <= 1,
        "无效的驱动记录长度或方向"
    );
    let filetime = i64::from_le_bytes(b[..8].try_into()?);
    let micros = (filetime / 10) - 11_644_473_600_000_000;
    let time = DateTime::from_timestamp_micros(micros)
        .context("时间戳无效")?
        .with_timezone(&Local);
    let lost = n.wrapping_sub(*seq).wrapping_sub(1);
    *seq = n;
    Ok(Packet {
        id: 0,
        time,
        source: name.into(),
        rx: rx == 1,
        len,
        data: b[24..24 + used as usize].to_vec(),
        lost,
        skipped: 0,
    })
}
pub fn demo(i: u32) -> Packet {
    let rx = i % 2 == 1;
    let bytes = if rx {
        format!(
            "OK,TEMP={:.1},V=3.30\r\n",
            24.0 + ((i as f32) * 0.27).sin() * 1.6
        )
    } else {
        "READ:TEMP?\r\n".into()
    };
    Packet::new("DEMO", rx, bytes.into_bytes())
}
static IN_USE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn issue(c: &Config, admin: bool, used: &[String]) -> Option<String> {
    if c.mode > 2 || c.name.is_empty() {
        return None;
    }
    if c.mode == 0 && used.iter().any(|n| n.eq_ignore_ascii_case(&c.name)) {
        return Some(format!(
            "{} · {} 已在本程序中使用，请先停止已有会话。",
            MODES[c.mode], c.name
        ));
    }
    if c.mode > 0 && !admin {
        return Some(format!(
            "{} · {} 需要管理员权限。请右键以管理员身份运行 TraceDesk。",
            MODES[c.mode], c.name
        ));
    }
    None
}
pub fn access_issue(c: &Config) -> Option<String> {
    issue(c, elevated(), &IN_USE.lock().unwrap())
}
struct Lease(String);
impl Drop for Lease {
    fn drop(&mut self) {
        IN_USE.lock().unwrap().retain(|v| v != &self.0)
    }
}
fn reserve(c: &Config) -> Result<Option<Lease>> {
    if c.mode > 0 {
        if let Some(message) = issue(c, elevated(), &[]) {
            bail!("{message}")
        }
        return Ok(None);
    }
    let mut used = IN_USE.lock().unwrap();
    if let Some(message) = issue(c, elevated(), &used) {
        bail!("{message}")
    }
    used.push(c.name.clone());
    Ok(Some(Lease(c.name.clone())))
}
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
mod metrics;
mod subscriptions;
pub use metrics::Traffic;
pub(crate) use subscriptions::Hub;
pub use subscriptions::Session;
fn run(c: Config, hub: &Hub, commands: Receiver<Vec<u8>>) -> Result<()> {
    if c.mode == 4 {
        return crate::net::capture(&c.name, hub);
    }
    use serialport::{DataBits::*, Parity, StopBits};
    let mut serial = if c.mode == 0 {
        let rate: u32 = c.baud.parse().context("波特率无效")?;
        ensure!(rate > 0, "波特率无效");
        let mut builder = serialport::new(&c.name, rate)
            .data_bits([Five, Six, Seven, Eight][c.bits])
            .parity([Parity::None, Parity::Odd, Parity::Even][c.parity])
            .stop_bits([StopBits::One, StopBits::Two][c.stop])
            .flow_control(
                [
                    serialport::FlowControl::None,
                    serialport::FlowControl::Hardware,
                    serialport::FlowControl::Software,
                ][c.flow],
            )
            .timeout(Duration::from_millis(300));
        if let Some(state) = c.dtr {
            builder = builder.dtr_on_open(state)
        }
        let mut port=builder.open().with_context(||format!("串口直连 · {} 打开失败。请检查参数并关闭占用端口的程序。监控其他程序的收发请选“串口监控”。",c.name))?;
        if c.flow != 1
            && let Some(state) = c.rts
        {
            port.write_request_to_send(state).context("设置 RTS 失败")?
        }
        hub.ready();
        Some(port)
    } else {
        None
    };
    let mut tap = if c.mode == 1 || c.mode == 2 {
        let path: Vec<u16> = format!(r"\\.\{}", c.name)
            .encode_utf16()
            .chain([0])
            .collect();
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                0x80000000,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            let err = std::io::Error::last_os_error();
            let hint = match err.raw_os_error() {
                Some(5 | 32) => {
                    "请检查其他 TraceDesk 进程是否独占此通道，以及驱动访问权限。监控不要求关闭串口调试助手。"
                }
                Some(2 | 3) => "通道已消失，请刷新设备树并重新选择接口。",
                _ => "请检查驱动状态及设备连接。",
            };
            bail!("{} · {} 打开失败。{err}。{hint}", MODES[c.mode], c.name)
        }
        hub.ready();
        Some(unsafe { File::from_raw_handle(h) })
    } else {
        None
    };
    let mut seq = 0;
    let mut buf = vec![0; FRAME * 32];
    let mut next = Instant::now();
    while !hub.stopped() {
        match commands.try_recv() {
            Ok(data) => {
                if let Some(p) = serial.as_mut() {
                    p.write_all(&data)?;
                    hub.publish(Packet::new(&c.name, false, data));
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            _ => {}
        }
        if let Some(p) = serial.as_mut() {
            let n = (p.bytes_to_read()? as usize).min(4096);
            if n > 0 {
                let used = p.read(&mut buf[..n])?;
                if used > 0 {
                    hub.publish(Packet::new(&c.name, true, buf[..used].to_vec()));
                    continue;
                }
            }
        } else if let Some(f) = tap.as_mut() {
            let n = f.read(&mut buf)?;
            ensure!(n % FRAME == 0, "驱动返回了不完整的记录");
            for chunk in buf[..n].chunks_exact(FRAME) {
                hub.publish(decode(&c.name, chunk, &mut seq)?);
            }
            if n > 0 {
                continue;
            }
        } else if Instant::now() >= next {
            hub.publish(demo(seq));
            seq = seq.wrapping_add(1);
            next = Instant::now() + Duration::from_millis(if seq % 2 == 1 { 90 } else { 550 });
        }
        thread::sleep(Duration::from_millis(7))
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame() {
        let mut b = [0; FRAME];
        b[..8].copy_from_slice(&116444736000000000i64.to_le_bytes());
        b[8] = 4;
        b[12] = 20;
        b[16] = 2;
        b[20] = 1;
        b[24] = 255;
        let mut seq = 1;
        let p = decode("TraceUSB1", &b, &mut seq).unwrap();
        assert_eq!(p.time.timestamp(), 0);
        assert_eq!(p.lost, 2);
        assert_eq!(p.size(), "2/20");
        assert_eq!(p.data, [255, 0]);
        b[16] = 22;
        assert!(decode("bad", &b, &mut seq).is_err())
    }
    #[test]
    fn dap_probe_bidirectional() {
        let mut seq = 0;
        let mut totals = [0usize; 2];
        for (i, payload) in [&[0u8, 4][..], &[0, 6, 0x32, 0x2e, 0x31, 0x2e, 0x31, 0][..]]
            .iter()
            .enumerate()
        {
            let mut frame = [0u8; FRAME];
            frame[..8].copy_from_slice(&116444736000000000i64.to_le_bytes());
            frame[8] = 1 + i as u8;
            frame[12] = payload.len() as u8;
            frame[16] = payload.len() as u8;
            frame[20] = i as u8;
            frame[24..24 + payload.len()].copy_from_slice(payload);
            let p = decode("TraceUSB1", &frame, &mut seq).unwrap();
            assert_eq!(p.rx, i == 1);
            assert_eq!(p.data.as_slice(), *payload);
            assert_eq!(p.lost, 0);
            totals[p.rx as usize] += p.len as usize;
        }
        assert_eq!(totals, [2, 8]);
    }
    #[test]
    fn formats() {
        assert_eq!(payload("0a F1", true).unwrap(), [10, 241]);
        assert!(payload("0g", true).is_err());
        let p = demo(1);
        assert!(p.matches(1, "TEMP"));
        assert!(p.matches(1, "4F 4B"));
        assert!(!p.matches(2, ""));
        let path = std::env::temp_dir().join(format!("trace-{}.jsonl", std::process::id()));
        save(&path, 0, std::iter::once(&p)).unwrap();
        assert_eq!(load(&path).unwrap()[0].data, p.data);
        std::fs::write(&path,"\u{feff}{\"Id\":2,\"Time\":\"2026-12-28T08:58:40.1234567+08:00\",\"Source\":\"COM1\",\"Incoming\":false,\"Length\":3,\"Data\":\"qwBB\"}").unwrap();
        assert_eq!(load(&path).unwrap()[0].data, [171, 0, 65]);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn stream() {
        let s = Session::start(Config {
            mode: 3,
            ..Default::default()
        });
        for rx in [false, true] {
            assert_eq!(
                s.input
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap()
                    .rx,
                rx
            )
        }
    }
}

#[cfg(test)]
#[test]
fn access_checks() {
    let mut c = Config {
        mode: 0,
        name: "COM5".into(),
        ..Default::default()
    };
    assert!(issue(&c, false, &[]).is_none());
    assert!(issue(&c, true, &["com5".into()]).unwrap().contains("已在"));
    c.mode = 1;
    c.name = "TraceSerial2".into();
    assert!(issue(&c, false, &[]).unwrap().contains("管理员"));
    assert!(issue(&c, true, &["COM5".into()]).is_none());
    assert!(issue(&c, true, &["TraceSerial2".into()]).is_none());
}
