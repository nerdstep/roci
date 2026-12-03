//! TCP and UDP ports in use, by process.

use std::{collections::HashMap, ffi::c_void, ptr::null_mut};

use anyhow::{Result, bail};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID,
        MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
        UDP_TABLE_OWNER_PID,
    },
    Networking::WinSock::{AF_INET, AF_INET6},
};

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
    for row in udp_rows::<MIB_UDPROW_OWNER_PID>(AF_INET)? {
        ports.entry(row.dwOwningPid).or_default().udp += 1;
    }
    for row in udp_rows::<MIB_UDP6ROW_OWNER_PID>(AF_INET6)? {
        ports.entry(row.dwOwningPid).or_default().udp += 1;
    }
    Ok(ports)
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
