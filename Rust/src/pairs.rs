use crate::capture::{devices, elevated};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::*, System::IO::DeviceIoControl,
};
use winreg::{RegKey, enums::*};
const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\TracePair";
const LIMIT: u32 = 16;
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub slot: u32,
    pub a: u32,
    pub b: u32,
    pub online: bool,
}
#[derive(Default)]
pub struct Status {
    pub installed: bool,
    pub ready: bool,
    pub auto: bool,
    pub list: Vec<Pair>,
}
pub fn path(name: &str) -> String {
    let w: Vec<_> = name.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 2048];
    let n = unsafe { QueryDosDeviceW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 {
        return String::new();
    }
    String::from_utf16_lossy(
        buf[..n as usize]
            .split(|c| *c == 0)
            .next()
            .unwrap_or_default(),
    )
}
pub fn peer(port: &str, target: &str) -> Option<String> {
    let a = port.strip_prefix("COM")?.parse::<u32>().ok()?;
    let b = target
        .strip_prefix(&format!(r"\Device\TracePairV{a}_"))?
        .parse::<u32>()
        .ok()?;
    (a != b && (1..=999).contains(&a) && (1..=999).contains(&b)).then(|| format!("COM{b}"))
}
fn decode(slot: u32, v: u32) -> Option<Pair> {
    let (a, b) = (v & 0xffff, v >> 16);
    (slot < LIMIT && a != b && (1..=999).contains(&a) && (1..=999).contains(&b)).then_some(Pair {
        slot,
        a,
        b,
        online: false,
    })
}
pub fn status() -> Status {
    let mut result = Status::default();
    let h = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(key) = h.open_subkey(SERVICE) else {
        return result;
    };
    result.installed = true;
    result.auto = key.get_value::<u32, _>("Start").ok() == Some(2);
    result.ready = path("TracePairManager") == r"\Device\TracePairManager";
    if let Ok(params) = key.open_subkey("Parameters") {
        for slot in 0..LIMIT {
            let v = params
                .get_value::<u32, _>(format!("Pair{slot:02}"))
                .unwrap_or(0);
            if let Some(mut p) = decode(slot, v) {
                p.online = [(p.a, p.b), (p.b, p.a)].iter().all(|(a, b)| {
                    path(&format!("COM{a}")) == format!(r"\Device\TracePairV{a}_{b}")
                        && path(&format!("TracePairTap{a}"))
                            == format!(r"\Device\TracePairTap{a}@PORT.COM{a}")
                });
                result.list.push(p)
            }
        }
    }
    result
}
fn parse(s: &str) -> Result<u32> {
    let text = s.trim().to_ascii_uppercase();
    let n = text
        .strip_prefix("COM")
        .unwrap_or(&text)
        .parse::<u32>()
        .context("请填写串口号")?;
    ensure!((1..=999).contains(&n), "端口编号范围为 1–999");
    Ok(n)
}
fn plan(list: &[Pair], ports: &[String], a: u32, b: u32) -> Result<Pair> {
    ensure!(a != b, "两个端口号不能相同");
    for number in [a, b] {
        ensure!(
            !ports
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&format!("COM{number}")))
                && !list.iter().any(|p| p.a == number || p.b == number),
            "COM{number} 已占用或已保存"
        );
    }
    let slot = (0..LIMIT)
        .find(|s| !list.iter().any(|p| p.slot == *s))
        .context("最多同时保存 16 对")?;
    Ok(Pair {
        a,
        b,
        slot,
        online: false,
    })
}
pub fn create(a: &str, b: &str) -> Result<()> {
    let p = plan(&status().list, &devices(0), parse(a)?, parse(b)?)?;
    manage(1, &p)
}
pub fn manage(op: u32, p: &Pair) -> Result<()> {
    ensure!(elevated(), "请以管理员身份运行");
    ensure!(
        path("TracePairManager") == r"\Device\TracePairManager",
        "请升级 TracePair 后重启 Windows"
    );
    let w: Vec<u16> = r"\\.\TracePairManager".encode_utf16().chain([0]).collect();
    let handle = unsafe {
        CreateFileW(
            w.as_ptr(),
            0x40000000,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error()).context("打开虚拟串口管理通道失败");
    }
    let file = unsafe { File::from_raw_handle(handle) };
    let command = [op, p.slot, p.a, p.b];
    let mut returned = 0;
    // CTL_CODE(FILE_DEVICE_UNKNOWN,0x801,METHOD_BUFFERED,FILE_WRITE_ACCESS)
    if unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            0x22a004,
            command.as_ptr().cast(),
            16,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        )
    } == 0
    {
        let err = std::io::Error::last_os_error();
        let hint = match err.raw_os_error() {
            Some(170 | 32) => "请先停止两端的直连和监控会话，再关闭其他占用端口的软件",
            Some(183 | 80) => "端口号已占用",
            _ => "请刷新串口对列表并核对驱动版本",
        };
        bail!("{hint}。{err}")
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairs_and_conflicts() {
        let mut list = vec![];
        for i in 0..16 {
            let p = plan(&list, &[], 11 + i * 2, 12 + i * 2).unwrap();
            assert_eq!(p.slot, i);
            assert_eq!(Some(p.clone()), decode(i, p.a | (p.b << 16)));
            list.push(p)
        }
        assert!(plan(&list, &[], 90, 91).is_err());
        list.remove(3);
        assert_eq!(plan(&list, &[], 90, 91).unwrap().slot, 3);
        assert!(plan(&list, &[], 11, 44).is_err());
        assert!(plan(&list, &["COM44".into()], 45, 44).is_err());
        assert!(parse("1000").is_err());
        assert_eq!(parse("com13").unwrap(), 13);
        assert!(decode(1, 0).is_none());
        assert!(decode(1, 11 | (11 << 16)).is_none());
    }
    #[test]
    fn exact_device() {
        assert_eq!(
            peer("COM11", r"\Device\TracePairV11_12").as_deref(),
            Some("COM12")
        );
        assert_eq!(peer("COM1", r"\Device\TracePairV11_12"), None);
        assert_eq!(peer("COM11", r"\Device\Serial11"), None)
    }
}
