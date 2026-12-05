//! The Wi-Fi connection's band and signal.
//!
//! Windows counts reading a network's name or an access point's address as using the
//! location, and shows its location icon. So this must not use `WlanGetNetworkBssList`,
//! `WlanGetAvailableNetworkList`, `WlanScan` or `wlan_intf_opcode_current_connection`.

use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use windows_sys::{
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::WiFi::{
            WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WLAN_INTF_OPCODE, WLAN_RATE_SET,
            WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle,
            WlanQueryInterface, wlan_interface_state_connected, wlan_intf_opcode_channel_number,
            wlan_intf_opcode_rssi,
        },
    },
    core::GUID,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Band {
    Ghz2_4,
    Ghz5,
    Ghz6,
}

#[derive(Debug, Clone)]
pub struct Connection {
    /// `None` if it can't be told for sure.
    pub band: Option<Band>,
    /// Percent.
    pub signal: u32,
    /// `None` on older versions of Windows.
    pub receive_mbps: Option<u32>,
}

/// `wlan_intf_opcode_realtime_connection_quality`, which `windows-sys` doesn't have yet.
const REALTIME_QUALITY: WLAN_INTF_OPCODE = 19;

/// `WLAN_REALTIME_CONNECTION_QUALITY`, up to its list of links.
#[repr(C)]
#[derive(Clone, Copy)]
struct Quality {
    phy: i32,
    percent: u32,
    receive_kbps: u32,
    transmit_kbps: u32,
    multi_link: i32,
    links: u32,
}

/// `WLAN_REALTIME_CONNECTION_QUALITY_LINK_INFO`
#[repr(C)]
#[derive(Clone, Copy)]
struct Link {
    id: u8,
    /// Microsoft's page says kHz, but it's MHz, like the field's name there.
    mhz: u32,
    bandwidth: u32,
    rssi: i32,
    rates: WLAN_RATE_SET,
}

fn band(mhz: u32) -> Option<Band> {
    match mhz {
        2400..2500 => Some(Band::Ghz2_4),
        5000..5925 => Some(Band::Ghz5),
        5925..7200 => Some(Band::Ghz6),
        _ => None,
    }
}

/// For when only the channel is known. 6 GHz reuses the numbers of the other bands, so this
/// leaves out the ones that are more likely to be 6 GHz.
fn channel_band(channel: u32) -> Option<Band> {
    match channel {
        5 => None, // the first one that 6 GHz access points prefer
        1..=14 => Some(Band::Ghz2_4),
        36..=144 if channel.is_multiple_of(4) => Some(Band::Ghz5),
        149..=177 => Some(Band::Ghz5),
        _ => None,
    }
}

/// Windows' own scale: -100 dBm is 0%, and -50 dBm is 100%.
fn percent(rssi: i32) -> u32 {
    (rssi.clamp(-100, -50) + 100) as u32 * 2
}

struct Client(HANDLE);

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: the handle is open.
        unsafe { WlanCloseHandle(self.0, null()) };
    }
}

/// Memory the Wi-Fi API allocated.
struct Owned<T>(*mut T);

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the API allocated it, and nothing else frees it.
            unsafe { WlanFreeMemory(self.0.cast::<c_void>()) };
        }
    }
}

fn check(what: &str, error: u32) -> Result<()> {
    if error != 0 {
        bail!("{what} failed: error {error}");
    }
    Ok(())
}

/// The first connected adapter, or `None` when Wi-Fi is off or not connected.
pub fn sample() -> Result<Option<Connection>> {
    let (mut version, mut handle) = (0, null_mut());
    // SAFETY: valid out-pointers.
    check("opening Wi-Fi", unsafe { WlanOpenHandle(2, null(), &mut version, &mut handle) })?;
    let client = Client(handle);

    let mut list = Owned::<WLAN_INTERFACE_INFO_LIST>(null_mut());
    // SAFETY: an open handle and a valid out-pointer.
    check("listing Wi-Fi adapters", unsafe { WlanEnumInterfaces(client.0, null(), &mut list.0) })?;
    // SAFETY: the list holds `dwNumberOfItems` adapters.
    let adapters = unsafe {
        let first = (&raw const (*list.0).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
        std::slice::from_raw_parts(first, (*list.0).dwNumberOfItems as usize)
    };
    match adapters.iter().find(|a| a.isState == wlan_interface_state_connected) {
        Some(adapter) => connection(&client, &adapter.InterfaceGuid).map(Some),
        None => Ok(None),
    }
}

fn connection(client: &Client, adapter: &GUID) -> Result<Connection> {
    quality(client, adapter).or_else(|_| basics(client, adapter))
}

/// Needs a recent version of Windows 11.
fn quality(client: &Client, adapter: &GUID) -> Result<Connection> {
    let (data, size) = query(client, adapter, REALTIME_QUALITY)?;
    let quality: Quality = read(&data, size, 0)?;
    // Wi-Fi 7 can use several bands at once. The highest is the one that says how good it is.
    let mut mhz = 0;
    for i in 0..quality.links as usize {
        let link: Link = read(&data, size, size_of::<Quality>() + i * size_of::<Link>())?;
        mhz = mhz.max(link.mhz);
    }
    Ok(Connection {
        band: band(mhz),
        signal: quality.percent,
        receive_mbps: Some(quality.receive_kbps / 1000),
    })
}

/// What older versions of Windows can say.
fn basics(client: &Client, adapter: &GUID) -> Result<Connection> {
    let (data, size) = query(client, adapter, wlan_intf_opcode_channel_number)?;
    let channel = read(&data, size, 0)?;
    let (data, size) = query(client, adapter, wlan_intf_opcode_rssi)?;
    let rssi = read(&data, size, 0)?;
    Ok(Connection { band: channel_band(channel), signal: percent(rssi), receive_mbps: None })
}

/// What Windows answers, and its size in bytes.
fn query(client: &Client, adapter: &GUID, what: WLAN_INTF_OPCODE) -> Result<(Owned<c_void>, u32)> {
    let (mut size, mut data) = (0, Owned::<c_void>(null_mut()));
    // SAFETY: valid pointers; the last one is optional.
    check("reading the Wi-Fi connection", unsafe {
        WlanQueryInterface(client.0, adapter, what, null(), &mut size, &mut data.0, null_mut())
    })?;
    Ok((data, size))
}

/// Reads a `T`, which must be valid for any bytes, such as a number or a struct of them.
fn read<T: Copy>(data: &Owned<c_void>, size: u32, at: usize) -> Result<T> {
    if data.0.is_null() || at + size_of::<T>() > size as usize {
        bail!("Windows said too little about the Wi-Fi connection");
    }
    // SAFETY: it's within the `size` bytes that Windows returned.
    Ok(unsafe { data.0.byte_add(at).cast::<T>().read_unaligned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands() {
        assert_eq!(band(2457), Some(Band::Ghz2_4));
        assert_eq!(band(5765), Some(Band::Ghz5));
        assert_eq!(band(6295), Some(Band::Ghz6));
        assert_eq!(band(0), None);
    }

    #[test]
    fn bands_by_channel() {
        assert_eq!(channel_band(1), Some(Band::Ghz2_4));
        assert_eq!(channel_band(11), Some(Band::Ghz2_4));
        assert_eq!(channel_band(48), Some(Band::Ghz5));
        assert_eq!(channel_band(149), Some(Band::Ghz5));
        // Could be, or can only be, 6 GHz.
        assert_eq!(channel_band(5), None);
        assert_eq!(channel_band(37), None);
        assert_eq!(channel_band(229), None);
    }

    #[test]
    fn signal_from_strength() {
        assert_eq!(percent(-110), 0);
        assert_eq!(percent(-75), 50);
        assert_eq!(percent(-40), 100);
    }

    /// As in Microsoft's `wlanapi.h`.
    #[test]
    fn layout() {
        assert_eq!(size_of::<Quality>(), 24);
        assert_eq!(size_of::<Link>(), 272);
    }
}
