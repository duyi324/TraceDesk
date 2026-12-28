use crate::{
    capture::{Packet, hex},
    inventory::Node,
};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{CStr, CString, c_void},
    sync::mpsc::{Receiver, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
#[derive(Clone)]
pub struct Adapter {
    pub bytes: [u64; 2],
    pub when: Instant,
    pub mac: Vec<u8>,
    pub mtu: u32,
    pub index: u32,
}
fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(s.split(|x| *x == 0).next().unwrap_or_default())
}
pub fn adapters() -> Result<Vec<Node>> {
    let mut table = std::ptr::null_mut();
    let rc = unsafe { GetIfTable2(&mut table) };
    ensure!(rc == 0 && !table.is_null(), "读取网卡失败 {rc}");
    let mut out = vec![];
    unsafe {
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        for r in rows {
            if r.Type == 24 || r.InterfaceAndOperStatusFlags._bitfield & 0x02 != 0 {
                continue;
            }
            let g = r.InterfaceGuid;
            let tail = u64::from_be_bytes(g.data4);
            let id = format!(
                r"\Device\NPF_{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
                g.data1,
                g.data2,
                g.data3,
                tail >> 48,
                tail & 0xffffffffffff
            );
            let mac = r.PhysicalAddress[..(r.PhysicalAddressLength as usize).min(32)].to_vec();
            out.push(Node {
                id,
                name: wide(&r.Alias),
                manufacturer: wide(&r.Description),
                hw: hex(&mac),
                class: "网络适配器".into(),
                problem: if r.OperStatus == 1 {
                    "已连接"
                } else {
                    "未连接"
                }
                .into(),
                net: Some(Adapter {
                    mac,
                    bytes: [r.InOctets, r.OutOctets],
                    index: r.InterfaceIndex,
                    mtu: r.Mtu,
                    when: Instant::now(),
                }),
                ..Default::default()
            });
        }
        FreeMibTable(table.cast());
    }
    out.sort_by_key(|n| n.problem == "未连接");
    Ok(out)
}
#[repr(C)]
struct Header {
    sec: i32,
    usec: i32,
    cap: u32,
    len: u32,
}
type Handle = *mut c_void;
struct Guard(Handle, unsafe extern "C" fn(Handle));
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) }
    }
}
pub fn capture(
    id: &str,
    tx: &SyncSender<Result<Packet>>,
    commands: Receiver<Vec<u8>>,
) -> Result<()> {
    let nic = adapters()?
        .into_iter()
        .find(|n| n.id == id)
        .context("网卡已断开")?;
    let mac = nic.net.unwrap().mac;
    ensure!(mac.len() == 6, "仅支持以太网帧接口");
    let name = CString::new(id)?;
    let mut err = [0i8; 256];
    unsafe {
        use libloading::os::windows::Library;
        let lib = Library::load_with_flags(r"C:\Windows\System32\Npcap\wpcap.dll", 0x900)
            .context("请先在本机安装 x64 Npcap，或选择流量统计")?;
        let open = lib.get::<unsafe extern "C" fn(*const i8, i32, i32, i32, *mut i8) -> Handle>(
            b"pcap_open_live",
        )?;
        let next = lib
            .get::<unsafe extern "C" fn(Handle, *mut *const Header, *mut *const u8) -> i32>(
                b"pcap_next_ex",
            )?;
        let link = lib.get::<unsafe extern "C" fn(Handle) -> i32>(b"pcap_datalink")?;
        let nonblock =
            lib.get::<unsafe extern "C" fn(Handle, i32, *mut i8) -> i32>(b"pcap_setnonblock")?;
        let close = lib.get(b"pcap_close")?;
        let h = open(name.as_ptr(), 65535, 0, 80, err.as_mut_ptr());
        ensure!(
            !h.is_null(),
            "Npcap 打开失败 {}",
            CStr::from_ptr(err.as_ptr()).to_string_lossy()
        );
        let _guard = Guard(h, *close);
        ensure!(link(h) == 1, "仅支持以太网帧");
        ensure!(nonblock(h, 1, err.as_mut_ptr()) == 0, "无法设置非阻塞读取");
        while !matches!(commands.try_recv(), Err(TryRecvError::Disconnected)) {
            let (mut header, mut data) = (std::ptr::null(), std::ptr::null());
            match next(h, &mut header, &mut data) {
                0 => std::thread::sleep(Duration::from_millis(15)),
                1 => {
                    ensure!(!header.is_null() && !data.is_null(), "空帧");
                    let hd = &*header;
                    if !(14..=65535).contains(&hd.cap) {
                        continue;
                    }
                    let buf = std::slice::from_raw_parts(data, hd.cap as usize);
                    let mut p = Packet::new(&nic.name, buf[6..12] != mac, buf.to_vec());
                    p.len = hd.len;
                    if let Some(t) = chrono::DateTime::from_timestamp_micros(
                        hd.sec as i64 * 1_000_000 + hd.usec as i64,
                    ) {
                        p.time = t.with_timezone(&chrono::Local)
                    }
                    tx.send(Ok(p))?;
                }
                _ => anyhow::bail!("网卡捕获中断"),
            }
        }
    }
    Ok(())
}
#[test]
fn list_interfaces() {
    for n in adapters().unwrap() {
        assert!(n.id.ends_with('}'));
        assert_eq!(n.id.len(), 50);
    }
}
