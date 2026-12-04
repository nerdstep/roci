//! TCP and UDP ports in use, by process.

use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    mem::transmute,
    ptr::null_mut,
};

use anyhow::{Result, bail};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID,
            MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID,
            TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
        },
        Networking::WinSock::{AF_INET, AF_INET6},
        System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Memory::{GetProcessHeap, HeapFree},
        },
    },
    core::PCSTR,
    s, w,
};

/// The ports that Windows hands out for connections that apps make. TCP and UDP each have
/// this many, unless someone changed it.
pub const TEMPORARY: usize = 16_384;
const FIRST_TEMPORARY: u16 = 49_152;

#[derive(Debug, Default, Clone)]
pub struct Ports {
    /// TCP ports it accepts connections on.
    pub listening: Vec<u16>,
    /// All its TCP sockets, listening ones included.
    pub tcp: usize,
    pub udp: usize,
}

/// By process ID. ID 0 holds connections that are closing and belong to nobody any more.
pub fn sample() -> Result<HashMap<u32, Ports>> {
    let mut ports: HashMap<u32, Ports> = HashMap::new();
    let mut add_tcp = |pid: u32, state: u32, port: u32| {
        let entry = ports.entry(pid).or_default();
        entry.tcp += 1;
        let port = u16::from_be(port as u16);
        if state == MIB_TCP_STATE_LISTEN as u32 && !entry.listening.contains(&port) {
            entry.listening.push(port);
        }
    };
    for row in tcp_rows::<MIB_TCPROW_OWNER_PID>(AF_INET)? {
        add_tcp(row.dwOwningPid, row.dwState, row.dwLocalPort);
    }
    for row in tcp_rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)? {
        add_tcp(row.dwOwningPid, row.dwState, row.dwLocalPort);
    }
    for (pid, _) in bound() {
        ports.entry(pid).or_default().tcp += 1;
    }
    for row in udp_rows::<MIB_UDPROW_OWNER_PID>(AF_INET)? {
        ports.entry(row.dwOwningPid).or_default().udp += 1;
    }
    for row in udp_rows::<MIB_UDP6ROW_OWNER_PID>(AF_INET6)? {
        ports.entry(row.dwOwningPid).or_default().udp += 1;
    }
    Ok(ports)
}

/// Temporary ports in use.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Temporary {
    pub tcp: Use,
    pub udp: Use,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Use {
    pub used: usize,
    /// The process with the most, and how many. 0 for connections that are closing.
    pub most: Option<(u32, usize)>,
}

impl Use {
    fn of(ports: impl Iterator<Item = (u32, u16)>) -> Self {
        let (mut all, mut by_process) = (HashSet::new(), HashMap::<u32, HashSet<u16>>::new());
        for (pid, port) in ports.filter(|&(_, port)| port >= FIRST_TEMPORARY) {
            all.insert(port);
            by_process.entry(pid).or_default().insert(port);
        }
        let by_process = by_process.into_iter().map(|(pid, ports)| (pid, ports.len()));
        Self { used: all.len(), most: by_process.max_by_key(|&(pid, count)| (count, pid)) }
    }
}

pub fn temporary() -> Result<Temporary> {
    let port = |port: u32| u16::from_be(port as u16);
    let tcp_4 = tcp_rows::<MIB_TCPROW_OWNER_PID>(AF_INET)?;
    let tcp_6 = tcp_rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)?;
    let tcp = tcp_4.iter().map(|r| (r.dwOwningPid, port(r.dwLocalPort)));
    let tcp = tcp.chain(tcp_6.iter().map(|r| (r.dwOwningPid, port(r.dwLocalPort))));
    let udp_4 = udp_rows::<MIB_UDPROW_OWNER_PID>(AF_INET)?;
    let udp_6 = udp_rows::<MIB_UDP6ROW_OWNER_PID>(AF_INET6)?;
    let udp = udp_4.iter().map(|r| (r.dwOwningPid, port(r.dwLocalPort)));
    let udp = udp.chain(udp_6.iter().map(|r| (r.dwOwningPid, port(r.dwLocalPort))));
    Ok(Temporary { tcp: Use::of(tcp.chain(bound())), udp: Use::of(udp) })
}

/// The process and port of TCP sockets that have a port but neither listen nor have a
/// connection. The documented tables leave these out. Most connections have one too.
///
/// PowerShell's `Get-NetTCPConnection` shows them as Bound. This uses what `netstat -q` does,
/// which isn't documented, so it finds nothing if a Windows version doesn't have it.
fn bound() -> Vec<(u32, u16)> {
    // MIB_TCPROW2 and MIB_TCP6ROW2, as `u32`s: their length, and where the port and process are.
    let tables = [
        (s!("InternalGetBoundTcpEndpointTable"), 7, 2, 5),
        (s!("InternalGetBoundTcp6EndpointTable"), 15, 5, 13),
    ];
    tables
        .into_iter()
        .flat_map(|(name, len, port, pid)| bound_table(name, len, port, pid))
        .collect()
}

fn bound_table(name: PCSTR, len: usize, port: usize, pid: usize) -> Vec<(u32, u16)> {
    type GetTable = unsafe extern "system" fn(*mut *mut u32, *mut c_void, u32) -> u32;
    // SAFETY: the library is loaded, since this module uses it, and both names end with a 0.
    let function = unsafe { GetProcAddress(GetModuleHandleW(w!("iphlpapi.dll")), name) };
    let Some(function) = function else { return Vec::new() };
    let mut table: *mut u32 = null_mut();
    // SAFETY: the function has this signature in every version that has it. It allocates the
    // table on the heap it's given: a count, then that many rows. It's freed once, after the
    // last use.
    unsafe {
        let get_table: GetTable = transmute(function);
        let heap = GetProcessHeap();
        if get_table(&mut table, heap, 0) != NO_ERROR || table.is_null() {
            return Vec::new();
        }
        let rows = std::slice::from_raw_parts(table.add(1), *table as usize * len);
        let found =
            rows.chunks_exact(len).map(|r| (r[pid], u16::from_be(r[port] as u16))).collect();
        HeapFree(heap, 0, table.cast());
        found
    }
}

fn tcp_rows<Row: Copy>(family: u16) -> Result<Vec<Row>> {
    // SAFETY: `rows` passes a buffer and its size.
    rows(|buffer, size| unsafe {
        GetExtendedTcpTable(buffer, size, 0, family.into(), TCP_TABLE_OWNER_PID_ALL, 0)
    })
}

fn udp_rows<Row: Copy>(family: u16) -> Result<Vec<Row>> {
    // SAFETY: `rows` passes a buffer and its size.
    rows(|buffer, size| unsafe {
        GetExtendedUdpTable(buffer, size, 0, family.into(), UDP_TABLE_OWNER_PID, 0)
    })
}

/// Reads a table: a `u32` count, then that many rows. `Row` must match the table.
fn rows<Row: Copy>(read: impl Fn(*mut c_void, *mut u32) -> u32) -> Result<Vec<Row>> {
    let mut size = 0;
    let mut buffer: Vec<u32> = Vec::new();
    loop {
        let pointer = if buffer.is_empty() { null_mut() } else { buffer.as_mut_ptr().cast() };
        match read(pointer, &mut size) {
            NO_ERROR if buffer.is_empty() => return Ok(Vec::new()),
            NO_ERROR => break,
            ERROR_INSUFFICIENT_BUFFER => {
                // Some room for sockets that open in between.
                buffer.resize(size as usize / 4 + 1024, 0);
                size = (buffer.len() * 4) as u32;
            }
            error => bail!("reading the port table failed: error {error}"),
        }
    }
    let first = buffer[1..].as_ptr().cast::<Row>();
    // SAFETY: Windows wrote the count and that many rows. Rows are made of `u32`s and
    // bytes, so they follow the count without padding.
    Ok((0..buffer[0] as usize).map(|i| unsafe { first.add(i).read_unaligned() }).collect())
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream, UdpSocket};

    use super::*;

    #[test]
    fn counts_ports_once() {
        let ports = [(1, 50_000), (1, 50_000), (1, 50_001), (2, 50_000), (2, 80), (0, 60_000)];
        let expected = Use { used: 3, most: Some((1, 2)) };
        assert_eq!(Use::of(ports.into_iter()), expected);
        assert_eq!(Use::of([].into_iter()), Use::default());
    }

    #[test]
    fn finds_this_process() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let me = std::process::id();
        let ports = sample().unwrap();
        assert_eq!(ports[&me].listening, [server.local_addr().unwrap().port()]);
        assert!(ports[&me].udp >= 1);
        let now = temporary().unwrap();
        assert!(now.tcp.used >= 2 && now.udp.used >= 1 && now.tcp.used <= TEMPORARY);
        // A connected socket has a hidden twin.
        let port = client.local_addr().unwrap().port();
        assert!(bound().is_empty() || bound().contains(&(me, port)), "{:?}", bound());
        drop(udp);
    }
}
