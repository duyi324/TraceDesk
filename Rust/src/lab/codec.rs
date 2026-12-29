//! Bounded literal byte expressions. We deliberately do not evaluate scripts.
use anyhow::{Result, anyhow, bail, ensure};

#[derive(Clone, Debug)]
enum Token {
    Byte(u8),
    Any,
    Sequence,
    Temperature,
    Echo,
    Crc,
}

#[derive(Clone, Debug)]
pub struct Expression(Vec<Token>);

pub const MAX_BYTES: usize = 4096;

impl Expression {
    pub fn parse(s: &str, pattern: bool, reply: bool) -> Result<Self> {
        ensure!(s.len() <= 16384, "表达式过长");
        let mut src = s.chars();
        let mut tokens = vec![];
        while let Some(c) = src.next() {
            match c {
                '\\' => {
                    let b = match src.next() {
                        Some('r') => b'\r',
                        Some('n') => b'\n',
                        Some('t') => b'\t',
                        Some('0') => 0,
                        Some(c @ ('\\' | '[' | ']' | '{' | '}')) => c as u8,
                        _ => bail!(r"无效转义，可用 \r \n \t \0 \\ \[ \{{"),
                    };
                    tokens.push(Token::Byte(b))
                }
                '[' => {
                    let mut raw = String::new();
                    loop {
                        match src.next() {
                            None => bail!("缺少 ]"),
                            Some(']') => break,
                            Some(c) if c.is_whitespace() => (),
                            Some(c) if c.is_ascii_hexdigit() || c == '?' => raw.push(c),
                            _ => bail!("方括号内须为十六进制字节或 ??"),
                        }
                    }
                    ensure!(
                        !raw.is_empty() && raw.len().is_multiple_of(2),
                        "HEX 须为完整的字节对"
                    );
                    for pair in raw.as_bytes().chunks_exact(2) {
                        tokens.push(if pair == b"??" && pattern {
                            Token::Any
                        } else {
                            Token::Byte(
                                u8::from_str_radix(std::str::from_utf8(pair)?, 16)
                                    .map_err(|_| anyhow!("只有匹配条件或期望值可使用 ??"))?,
                            )
                        });
                    }
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match src.next() {
                            None => bail!("缺少 }}"),
                            Some('}') => break,
                            Some(c) => name.push(c),
                        }
                    }
                    ensure!(!pattern, "匹配条件不支持变量，请使用 [??]");
                    tokens.push(match name.as_str() {
                        "seq" => Token::Sequence,
                        "temp" => Token::Temperature,
                        "echo" if reply => Token::Echo,
                        "crc16" if !tokens.is_empty() => Token::Crc,
                        _ => bail!("此处不能使用 {{{name}}}"),
                    })
                }
                _ => tokens.extend(c.encode_utf8(&mut [0; 4]).bytes().map(Token::Byte)),
            }
            ensure!(tokens.len() <= MAX_BYTES, "表达式超过 4096 字节");
        }
        ensure!(!tokens.is_empty(), "请输入内容");
        if pattern {
            ensure!(
                tokens.iter().any(|t| matches!(t, Token::Byte(_))),
                "模式至少需要一个固定字节"
            );
        }
        Ok(Self(tokens))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn matches(&self, buf: &[u8]) -> bool {
        buf.len() == self.len()
            && self.0.iter().zip(buf).all(|(t, b)| match t {
                Token::Any => true,
                Token::Byte(x) => x == b,
                _ => false,
            })
    }

    pub fn render(&self, seq: u64, request: &[u8]) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(self.len());
        for t in &self.0 {
            match t {
                Token::Byte(x) => bytes.push(*x),
                Token::Any => bail!("通配符不能发送"),
                Token::Sequence => bytes.extend(seq.to_string().bytes()),
                Token::Temperature => {
                    bytes.extend(format!("{:.1}", 22.0 + (seq % 61) as f32 * 0.1).bytes())
                }
                Token::Echo => bytes.extend_from_slice(request),
                Token::Crc => {
                    let crc = crate::capture::checksum(&bytes, 0xa001);
                    bytes.extend(crc.to_le_bytes());
                }
            }
            ensure!(bytes.len() <= MAX_BYTES, "展开后的发送数据超过 4096 字节");
        }
        Ok(bytes)
    }
}

pub fn encode(s: &str) -> Result<Vec<u8>> {
    Expression::parse(s, false, false)?.render(1, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_hex_utf8_wildcards_and_rtu() {
        assert_eq!(
            encode(r"A[00 ff]你\r\n").unwrap(),
            [b"A\0\xff".as_slice(), "你\r\n".as_bytes()].concat()
        );
        assert_eq!(
            encode("[01 03 00 00 00 02]{crc16}").unwrap(),
            [1, 3, 0, 0, 0, 2, 0xc4, 0x0b]
        );
        assert!(
            Expression::parse("[0a ??]Z", true, false)
                .unwrap()
                .matches(b"\n\0Z")
        );
        for bad in [
            "[GG]",
            "[0]",
            "[]",
            "[01",
            "{malformed",
            "{echo}",
            "[??]",
            "{crc16}",
            "\\x",
        ] {
            assert!(encode(bad).is_err(), "{bad}");
        }
        assert!(Expression::parse("[??]", true, false).is_err());
        assert!(
            Expression::parse("{echo}{echo}", false, true)
                .unwrap()
                .render(1, &vec![0; 3000])
                .is_err()
        );
    }
}
