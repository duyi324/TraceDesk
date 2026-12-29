use super::*;

fn varint(data: &[u8], pos: &mut usize) -> Result<u64> {
    let mut value = 0;
    for i in 0..10 {
        let byte = *data.get(*pos).ok_or_else(|| anyhow!("Varint 不完整"))?;
        *pos += 1;
        ensure!(i < 9 || byte <= 1, "Varint 超出 64 位");
        value |= ((byte & 0x7f) as u64) << (i * 7);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    bail!("无效 Varint")
}

pub(super) fn protobuf(d: &[u8]) -> Result<Vec<Field>> {
    let mut fields = vec![];
    let mut pos = 0;
    while pos < d.len() {
        ensure!(fields.len() < LIMIT, "超过 256 个字段，请缩小报文范围");
        let at = pos;
        let tag = varint(d, &mut pos)?;
        let id = tag >> 3;
        ensure!((1..=0x1fffffff).contains(&id), "偏移 {at} 的字段编号无效");
        let (wire, value) = match tag & 7 {
            0 => {
                let x = varint(d, &mut pos)?;
                let zigzag = (x >> 1) as i64 ^ -((x & 1) as i64);
                ("varint", format!("{x}   ZigZag {zigzag}"))
            }
            1 => {
                let bytes = d
                    .get(pos..pos + 8)
                    .ok_or_else(|| anyhow!("fixed64 不完整"))?;
                pos += 8;
                (
                    "fixed64",
                    format!(
                        "{}    double {:e}",
                        u64::from_le_bytes(bytes.try_into()?),
                        f64::from_le_bytes(bytes.try_into()?)
                    ),
                )
            }
            2 => {
                let len = usize::try_from(varint(d, &mut pos)?)?;
                ensure!(len <= d.len() - pos, "LEN 字段越过报文末尾");
                let value = &d[pos..pos + len];
                pos += len;
                let desc = match std::str::from_utf8(value) {
                    Ok(s) if !s.chars().any(char::is_control) => format!(
                        "{len} B    {:?}{}",
                        s.chars().take(90).collect::<String>(),
                        if s.chars().count() > 90 { "…" } else { "" }
                    ),
                    _ => format!("{len} B    {}", preview(value)),
                };
                ("LEN", desc)
            }
            5 => {
                let bytes = d
                    .get(pos..pos + 4)
                    .ok_or_else(|| anyhow!("fixed32 不完整"))?;
                pos += 4;
                (
                    "fixed32",
                    format!(
                        "{}    float {:e}",
                        u32::from_le_bytes(bytes.try_into()?),
                        f32::from_le_bytes(bytes.try_into()?)
                    ),
                )
            }
            3 | 4 => bail!("暂不解析旧版 group 字段"),
            _ => bail!("偏移 {at} 的 wire type 无效"),
        };
        fields.push(Field::new(at, pos - at, format!("#{id} {wire}"), value));
    }
    Ok(fields)
}

fn value(bytes: &[u8], ty: &str, big: bool) -> String {
    let mut v = 0u64;
    for i in 0..bytes.len() {
        v = (v << 8) | bytes[if big { i } else { bytes.len() - 1 - i }] as u64;
    }
    match ty {
        "float" => f32::from_bits(v as u32).to_string(),
        "double" => f64::from_bits(v).to_string(),
        s if s.starts_with("int") => {
            let shift = 64 - 8 * bytes.len();
            (((v << shift) as i64) >> shift).to_string()
        }
        _ => v.to_string(),
    }
}
pub(super) fn structure(d: &[u8], schema: &str, big: bool, packed: bool) -> Result<Vec<Field>> {
    ensure!(schema.len() <= 8192, "结构声明过长");
    let cleaned = schema
        .lines()
        .map(|s| s.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    let body = if let Some((prefix, tail)) = cleaned.split_once('{') {
        ensure!(
            prefix.split_whitespace().any(|t| t == "struct"),
            "仅支持单个平面 struct"
        );
        let (body, rest) = tail
            .split_once('}')
            .ok_or_else(|| anyhow!("缺少结构体结束符"))?;
        ensure!(
            !rest.contains(['{', '}']) && rest.matches(';').count() <= 1,
            "每次只解析一个结构体"
        );
        body
    } else {
        &cleaned
    };
    let mut out = vec![];
    let mut pos = 0usize;
    let mut seen = HashSet::new();
    for field in body.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        ensure!(out.len() < LIMIT, "结构体字段过多");
        let (ty, definition) = field
            .split_once(char::is_whitespace)
            .ok_or_else(|| anyhow!("字段缺少类型或名称"))?;
        let width = match ty {
            "int8_t" | "uint8_t" | "char" => 1,
            "int16_t" | "uint16_t" => 2,
            "int32_t" | "uint32_t" | "float" => 4,
            "int64_t" | "uint64_t" | "double" => 8,
            _ => bail!("不支持类型 {ty}，请使用固定宽度整数、float、double 或 char"),
        };
        let (name, count) = if let Some((name, arr)) = definition.trim().split_once('[') {
            let raw = arr
                .strip_suffix(']')
                .ok_or_else(|| anyhow!("数组须指定固定长度"))?;
            (name.trim(), raw.trim().parse::<usize>()?)
        } else {
            (definition.trim(), 1)
        };
        ensure!(
            name.len() <= 64
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !name.as_bytes()[0].is_ascii_digit()
                && seen.insert(name),
            "字段名重复或格式无效"
        );
        ensure!((1..=4096).contains(&count), "数组长度须为 1–4096");
        if !packed {
            pos = pos.next_multiple_of(width)
        }
        let size = width * count;
        let bytes = d
            .get(pos..pos + size)
            .ok_or_else(|| anyhow!("字段 {name} 需要从偏移 {pos} 读取 {size} 字节"))?;
        let content = if ty == "char" {
            let raw = bytes.split(|&b| b == 0).next().unwrap_or_default();
            format!(
                "{:?}",
                String::from_utf8_lossy(raw)
                    .chars()
                    .take(96)
                    .collect::<String>()
            )
        } else {
            let nums = bytes
                .chunks_exact(width)
                .take(24)
                .map(|v| value(v, ty, big))
                .collect::<Vec<_>>()
                .join(", ");
            if count > 1 {
                format!("[{nums}{}]", if count > 24 { ", …" } else { "" })
            } else {
                nums
            }
        };
        out.push(Field::new(pos, size, format!("{name} ({ty})"), content));
        pos += size;
    }
    ensure!(!out.is_empty(), "请先输入字段声明");
    Ok(out)
}
