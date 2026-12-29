//! Byte-exact protocol interpretations, shared by live rows, replay and the inspector.
mod fields;
mod ui;
use super::*;
use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
const KINDS: [&str; 4] = ["Modbus TCP", "CAN / CAN FD", "Protobuf", "C 结构体"];
const LIMIT: usize = 256;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Decoder {
    kind: usize,
    start: usize,
    big: bool,
    packed: bool,
    schema: String,
    ethernet: bool,
    #[serde(skip)]
    pub inspect: bool,
    #[serde(skip)]
    pub jump: Option<usize>,
    #[serde(skip)]
    problem: String,
}
impl Default for Decoder {
    fn default() -> Self {
        Self {
            kind: 0,
            start: 0,
            big: false,
            packed: true,
            ethernet: false,
            inspect: false,
            jump: None,
            schema: "uint8_t id; int16_t temp; float value; char name[8];".into(),
            problem: String::new(),
        }
    }
}
struct Field {
    at: usize,
    size: usize,
    name: String,
    value: String,
}
impl Field {
    fn new(at: usize, size: usize, name: impl Into<String>, value: impl ToString) -> Self {
        Self {
            at,
            size,
            name: name.into(),
            value: value.to_string(),
        }
    }
}
fn be16(data: &[u8]) -> u16 {
    u16::from_be_bytes([data[0], data[1]])
}
fn preview(data: &[u8]) -> String {
    let n = data.len().min(48);
    format!(
        "{}{}",
        hex(&data[..n]),
        if data.len() > n { " …" } else { "" }
    )
}
impl Decoder {
    pub(super) fn valid(&self) -> bool {
        self.kind < KINDS.len() && self.schema.len() <= 8192 && self.start <= 65535
    }
    fn decode(&self, data: &[u8]) -> Result<Vec<Field>> {
        let mut d = data
            .get(self.start..)
            .ok_or_else(|| anyhow!("偏移超过报文长度"))?;
        ensure!(!d.is_empty(), "起始位置无数据");
        let mut first = self.start;
        if self.kind == 0 && self.ethernet {
            let (offset, len) = tcp_payload(d)?;
            first += offset;
            d = &d[offset..offset + len];
        }
        let mut out = match self.kind {
            0 => modbus(d)?,
            1 => can(d)?,
            2 => fields::protobuf(d)?,
            3 => fields::structure(d, &self.schema, self.big, self.packed)?,
            _ => bail!("未选择协议"),
        };
        for f in &mut out {
            f.at += first;
        }
        Ok(out)
    }
    pub(super) fn summary(&self, data: &[u8]) -> String {
        match self.decode(data) {
            Ok(fields) => {
                let mut s = String::new();
                for f in fields.iter().take(16) {
                    if s.len() > 480 {
                        break;
                    }
                    s.push_str(&format!("{}={}   ", f.name, f.value));
                }
                if s.len() > 480 || fields.len() > 16 {
                    s.push('…')
                }
                s
            }
            Err(e) => format!("无法解码   {e}"),
        }
    }
}

// Select the exact TCP payload from one unfragmented Ethernet frame. Never parse
// Ethernet padding as another Modbus ADU, or imply cross-segment reassembly.
fn tcp_payload(d: &[u8]) -> Result<(usize, usize)> {
    ensure!(d.len() >= 14, "以太网帧不完整");
    let mut ip = 14;
    let mut typ = be16(&d[12..]);
    for _ in 0..2 {
        if !matches!(typ, 0x8100 | 0x88a8) {
            break;
        }
        ensure!(d.len() >= ip + 4, "VLAN 头不完整");
        typ = be16(&d[ip + 2..]);
        ip += 4;
    }
    let (tcp, end) = match typ {
        0x0800 => {
            ensure!(d.len() >= ip + 20 && d[ip] >> 4 == 4, "无效 IPv4 首部");
            ensure!(
                d[ip + 9] == 6 && be16(&d[ip + 6..]) & 0x3fff == 0,
                "只支持未分片 TCP"
            );
            let h = (d[ip] & 15) as usize * 4;
            ensure!(h >= 20, "IPv4 首部长度无效");
            (ip + h, ip + be16(&d[ip + 2..]) as usize)
        }
        0x86dd => {
            ensure!(
                d.len() >= ip + 40 && d[ip] >> 4 == 6 && d[ip + 6] == 6,
                "仅支持无扩展首部的 IPv6 TCP"
            );
            (ip + 40, ip + 40 + be16(&d[ip + 4..]) as usize)
        }
        _ => bail!("以太网类型不是 IPv4 / IPv6"),
    };
    ensure!(end <= d.len() && tcp + 20 <= end, "TCP 报文不完整");
    let h = usize::from(d[tcp + 12] >> 4) * 4;
    ensure!(h >= 20 && tcp + h < end, "TCP 头无效或无数据");
    Ok((tcp + h, end - tcp - h))
}
fn modbus(d: &[u8]) -> Result<Vec<Field>> {
    let mut at = 0;
    let mut fields = vec![];
    while at < d.len() {
        let frame = &d[at..];
        ensure!(frame.len() >= 8, "偏移 {at} 处 MBAP 头不完整");
        let len = be16(&frame[4..]) as usize;
        ensure!(
            be16(&frame[2..]) == 0 && (2..=254).contains(&len),
            "MBAP 协议标识或长度无效"
        );
        ensure!(
            frame.len() >= 6 + len,
            "TCP 段不完整，需要 {} 字节",
            6 + len
        );
        let function = frame[7];
        let name = match function & 0x7f {
            1 => "读线圈",
            2 => "读离散输入",
            3 => "读保持寄存器",
            4 => "读输入寄存器",
            5 => "写线圈",
            6 => "写寄存器",
            15 => "写多线圈",
            16 => "写多寄存器",
            _ => "其他",
        };
        fields.extend([
            Field::new(at, 2, "事务 ID", be16(frame)),
            Field::new(at + 2, 2, "协议 ID", 0),
            Field::new(at + 4, 2, "长度", len),
            Field::new(at + 6, 1, "单元", frame[6]),
            Field::new(at + 7, 1, "功能码", format!("{function:02X} {name}")),
        ]);
        let payload = &frame[8..6 + len];
        match (function, payload) {
            (128.., [code]) => fields.push(Field::new(at + 8, 1, "异常码", code)),
            (128.., _) => bail!("异常应答长度无效"),
            (1..=4, [n, values @ ..])
                if *n as usize == values.len()
                    && (function <= 2 || values.len() % 2 == 0)
                    && !values.is_empty()
                    && payload.len() != 4 =>
            {
                fields.push(Field::new(at + 8, 1, "字节数", n));
                if function <= 2 {
                    fields.push(Field::new(at + 9, values.len(), "状态", preview(values)))
                } else {
                    for (i, v) in values.chunks_exact(2).enumerate() {
                        fields.push(Field::new(
                            at + 9 + i * 2,
                            2,
                            format!("寄存器[{i}]"),
                            be16(v),
                        ));
                    }
                }
            }
            (1..=6 | 15 | 16, [_, _, _, _]) => {
                fields.push(Field::new(at + 8, 2, "起始地址", be16(payload)));
                fields.push(Field::new(
                    at + 10,
                    2,
                    if matches!(function, 5 | 6) {
                        "写入值"
                    } else {
                        "数量"
                    },
                    be16(&payload[2..]),
                ));
            }
            (15 | 16, [_, _, _, _, n, values @ ..]) => {
                let count = be16(&payload[2..]) as usize;
                ensure!(
                    *n as usize == values.len()
                        && values.len()
                            == if function == 16 {
                                count * 2
                            } else {
                                count.div_ceil(8)
                            },
                    "写请求字节数无效"
                );
                fields.extend([
                    Field::new(at + 8, 2, "起始地址", be16(payload)),
                    Field::new(at + 10, 2, "数量", count),
                    Field::new(at + 12, 1, "字节数", n),
                    Field::new(at + 13, values.len(), "数据", preview(values)),
                ]);
            }
            (_, b) if !b.is_empty() => fields.push(Field::new(at + 8, b.len(), "数据", preview(b))),
            _ => (),
        }
        ensure!(fields.len() <= LIMIT, "单包解码超过 256 个字段");
        at += 6 + len;
    }
    Ok(fields)
}

fn can(d: &[u8]) -> Result<Vec<Field>> {
    if d.is_ascii()
        && d.iter()
            .all(|b| b.is_ascii_graphic() || b.is_ascii_whitespace())
    {
        let s = std::str::from_utf8(d)?.trim_end_matches(['\r', '\n']);
        if let Some((id, body)) = s.split_once('#') {
            ensure!(matches!(id.len(), 3 | 8), "CAN ID 需要 3 或 8 位十六进制");
            let n = u32::from_str_radix(id, 16)?;
            let fd = body.starts_with('#');
            let offset = id.len() + 1 + if fd { 2 } else { 0 };
            let data = s
                .get(offset..)
                .ok_or_else(|| anyhow!("CAN FD 缺少标志位"))?;
            let flags = if fd {
                u8::from_str_radix(&body[1..2], 16)?
            } else {
                0
            };
            let len = data.len() / 2;
            ensure!(
                data.len() % 2 == 0
                    && data.bytes().all(|b| b.is_ascii_hexdigit())
                    && len <= if fd { 64 } else { 8 },
                "CAN 数据长度或内容无效"
            );
            ensure!(
                n <= if id.len() == 3 { 0x7ff } else { 0x1fff_ffff },
                "CAN ID 越界"
            );
            let mut fields = vec![Field::new(
                0,
                id.len(),
                if fd { "CAN FD ID" } else { "CAN ID" },
                format!("0x{id}"),
            )];
            if fd {
                fields.push(Field::new(offset - 1, 1, "标志", format!("{flags:X}")))
            }
            fields.push(Field::new(
                offset,
                data.len(),
                format!("数据 {len} B"),
                data,
            ));
            return Ok(fields);
        }
        if let Some(b't' | b'T' | b'r' | b'R') = s.as_bytes().first() {
            let ext = d[0].is_ascii_uppercase();
            let rtr = d[0].eq_ignore_ascii_case(&b'r');
            let size = if ext { 8 } else { 3 };
            ensure!(s.len() >= size + 2, "SLCAN 头不完整");
            let id = u32::from_str_radix(&s[1..1 + size], 16)?;
            let len = u8::from_str_radix(&s[1 + size..2 + size], 16)? as usize;
            let encoded = if rtr { 0 } else { len * 2 };
            ensure!(
                id <= if ext { 0x1fff_ffff } else { 0x7ff } && len <= 8,
                "SLCAN ID 或 DLC 无效"
            );
            let tail = &s[2 + size..];
            ensure!(
                (tail.len() == encoded || tail.len() == encoded + 4)
                    && tail.bytes().all(|b| b.is_ascii_hexdigit()),
                "SLCAN 数据长度不符"
            );
            let mut result = vec![
                Field::new(0, 1, "类型", if rtr { "远程帧" } else { "数据帧" }),
                Field::new(1, size, "CAN ID", format!("0x{id:X}")),
                Field::new(1 + size, 1, "DLC", len),
            ];
            if encoded != 0 {
                result.push(Field::new(2 + size, encoded, "数据", &tail[..encoded]))
            }
            if tail.len() > encoded {
                result.push(Field::new(
                    2 + size + encoded,
                    4,
                    "时间戳",
                    &tail[encoded..],
                ))
            }
            return Ok(result);
        }
    }
    ensure!(
        matches!(d.len(), 16 | 72),
        "支持 SocketCAN 16 / 72 B、SLCAN、ID#数据 或 ID##标志数据"
    );
    let raw = u32::from_le_bytes(d[..4].try_into()?);
    let ext = raw & 0x8000_0000 != 0;
    let rtr = raw & 0x4000_0000 != 0;
    let err = raw & 0x2000_0000 != 0;
    let id = raw & 0x1fff_ffff;
    let len = d[4] as usize;
    let fd = d.len() == 72;
    ensure!(
        len <= d.len() - 8 && (ext || err || id <= 0x7ff) && !(rtr && fd),
        "CAN ID、长度或标志无效"
    );
    let mut fields = vec![
        Field::new(
            0,
            4,
            if fd { "CAN FD ID" } else { "CAN ID" },
            format!(
                "0x{id:X}  {}  {}",
                if ext { "扩展" } else { "标准" },
                if err {
                    "错误帧"
                } else if rtr {
                    "远程帧"
                } else {
                    "数据帧"
                }
            ),
        ),
        Field::new(4, 1, "长度", len),
    ];
    if fd {
        fields.push(Field::new(
            5,
            1,
            "标志",
            format!("BRS={} ESI={}", d[5] & 1, d[5] >> 1 & 1),
        ))
    }
    if !rtr && len > 0 {
        fields.push(Field::new(8, len, "数据", hex(&d[8..8 + len])))
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn register_offsets_inside_ipv4_vlan() {
        let adu = [0, 42, 0, 0, 0, 7, 1, 3, 4, 0, 250, 0, 130];
        let mut bytes = vec![0; 58];
        bytes[12..14].copy_from_slice(&[0x81, 0]);
        bytes[16..18].copy_from_slice(&[8, 0]);
        bytes[18] = 0x45;
        bytes[21] = 53;
        bytes[27] = 6;
        bytes[50] = 0x50;
        bytes.extend(adu);
        bytes.extend([0, 0, 0]);
        let codec = Decoder {
            ethernet: true,
            ..Default::default()
        };
        let fields = codec.decode(&bytes).unwrap();
        assert_eq!(fields[6].value, "250");
        assert_eq!(fields[6].at, 67);
        assert_eq!(modbus(&[adu, adu].concat()).unwrap().len(), 16);
        bytes[24] = 0x20;
        assert!(codec.decode(&bytes).is_err());
        assert!(modbus(&adu[..12]).is_err());
    }
    #[test]
    fn can_formats() {
        let mut fd = [0; 72];
        fd[..5].copy_from_slice(&[1, 2, 3, 0x80, 64]);
        assert_eq!(can(&fd).unwrap()[1].value, "64");
        assert!(can(b"123#1122").is_ok());
        assert!(can(b"123##1aabbcc").is_ok());
        assert!(can(b"t12321122\r").is_ok());
        assert!(can(b"R123456784").is_ok());
        assert!(can(b"t123400").is_err());
        assert!(can(b"FFF#11").is_err());
    }
    #[test]
    fn natural_alignment_packed_and_signed() {
        let s = "typedef struct { uint8_t id; int16_t temp; float value; char name[3]; } Sensor;";
        let bytes = [10, 0, 0xFE, 0xFF, 0, 0, 0x80, 0x3f, b'O', b'K', 0];
        let data = fields::structure(&bytes, s, false, false).unwrap();
        assert_eq!(data[1].at, 2);
        assert_eq!(data[1].value, "-2");
        assert_eq!(data[2].value, "1");
        assert_eq!(data[3].value, "\"OK\"");
        assert_eq!(
            fields::structure(&[1, 2, 3], "uint8_t a; uint16_t b;", true, true).unwrap()[1].value,
            "515"
        );
        assert!(fields::structure(&bytes, "char a[9999999999];", true, true).is_err());
        assert!(fields::structure(&bytes, "uint16_t *p;", true, true).is_err());
    }
    #[test]
    fn proto_bounds() {
        let data = fields::protobuf(&[8, 150, 1, 18, 2, b'H', b'i', 29, 0, 0, 0x80, 0x3f]).unwrap();
        assert!(data[0].value.starts_with("150"));
        assert!(data[1].value.contains("Hi"));
        assert_eq!(data[2].at, 7);
        assert!(fields::protobuf(&[8, 255, 255, 255, 255, 255, 255, 255, 255, 255, 2]).is_err());
        assert!(fields::protobuf(&[18, 255, 255, 255, 255, 255, 255, 255, 255, 255, 1]).is_err());
        assert!(fields::protobuf(&[0]).is_err());
    }
    #[test]
    fn arbitrary_bytes_never_index_out_of_bounds() {
        let mut seed = 1u32;
        for n in 0..512 {
            let b: Vec<u8> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 24) as u8
                })
                .collect();
            for kind in 0..KINDS.len() {
                let cfg = Decoder {
                    kind,
                    ..Default::default()
                };
                if let Ok(row) = cfg.decode(&b) {
                    assert!(row.iter().all(|f| f.at + f.size <= b.len()))
                }
            }
        }
    }
}
