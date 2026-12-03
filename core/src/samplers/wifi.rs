//! The Wi-Fi connection's band and signal. The network's name and the access point's
//! address are used to look up the band, and never leave this module.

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
            WLAN_BSS_ENTRY, WLAN_BSS_LIST, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO,
            WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
            WlanGetNetworkBssList, WlanOpenHandle, WlanQueryInterface,
            wlan_interface_state_connected, wlan_intf_opcode_current_connection,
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
    /// `None` if the access point isn't in the latest scan.
    pub band: Option<Band>,
    pub mhz: Option<u32>,
    /// Percent.
    pub signal: u32,
    pub receive_mbps: u32,
}

fn band(mhz: u32) -> Option<Band> {
    match mhz {
        2400..2500 => Some(Band::Ghz2_4),
        5000..5925 => Some(Band::Ghz5),
        5925..7200 => Some(Band::Ghz6),
        _ => None,
    }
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
    let (mut size, mut data) = (0, Owned::<c_void>(null_mut()));
    // SAFETY: valid pointers; the last one is optional.
    check("reading the Wi-Fi connection", unsafe {
        WlanQueryInterface(
            client.0,
            adapter,
            wlan_intf_opcode_current_connection,
            null(),
            &mut size,
            &mut data.0,
            null_mut(),
        )
    })?;
    // SAFETY: this query returns a WLAN_CONNECTION_ATTRIBUTES.
    let now = unsafe { (*data.0.cast::<WLAN_CONNECTION_ATTRIBUTES>()).wlanAssociationAttributes };

    let mut list = Owned::<WLAN_BSS_LIST>(null_mut());
    // SAFETY: valid pointers, and `now` outlives the call.
    check("reading the Wi-Fi scan", unsafe {
        WlanGetNetworkBssList(
            client.0,
            adapter,
            &now.dot11Ssid,
            now.dot11BssType,
            1, // a secured network
            null(),
            &mut list.0,
        )
    })?;
    // SAFETY: the list holds `dwNumberOfItems` access points.
    let access_points = unsafe {
        let first = (&raw const (*list.0).wlanBssEntries).cast::<WLAN_BSS_ENTRY>();
        std::slice::from_raw_parts(first, (*list.0).dwNumberOfItems as usize)
    };
    let connected = access_points.iter().find(|ap| ap.dot11Bssid == now.dot11Bssid);
    let mhz = connected.map(|ap| ap.ulChCenterFrequency / 1000);
    Ok(Connection {
        band: mhz.and_then(band),
        mhz,
        signal: now.wlanSignalQuality,
        receive_mbps: now.ulRxRate / 1000,
    })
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
}
