//! The displays in use, with their resolution and refresh rate.

use std::{mem::size_of, ptr::null_mut};

use anyhow::{Result, bail};
use windows_sys::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    },
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    Graphics::Gdi::{DEVMODEW, EnumDisplaySettingsW},
};

#[derive(Debug, Clone)]
pub struct Display {
    /// Stays the same while the monitor is on the same connector.
    pub id: String,
    /// The monitor's own name, such as `M32U`. Can be empty.
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Rounded: 143.99 is 144.
    pub hz: u32,
    /// What Windows calls its output, such as `\\.\DISPLAY1`. Changes when displays do.
    device: String,
}

/// The fastest refresh rate at the resolution it has now.
pub fn fastest(display: &Display) -> Option<u32> {
    const INTERLACED: u32 = 2;
    let device: Vec<u16> = display.device.encode_utf16().chain([0]).collect();
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let modes = (0..).map_while(|n| {
        // SAFETY: the name ends with a 0, and `mode` says how big it is.
        let found = unsafe { EnumDisplaySettingsW(device.as_ptr(), n, &mut mode) } != 0;
        // SAFETY: for a display, these flags are the ones in use.
        let flags = unsafe { mode.Anonymous2.dmDisplayFlags };
        found.then_some((mode.dmPelsWidth, mode.dmPelsHeight, flags, mode.dmDisplayFrequency))
    });
    modes
        .filter(|&(width, height, flags, _)| {
            (width, height) == (display.width, display.height) && flags & INTERLACED == 0
        })
        .map(|(_, _, _, hz)| hz)
        .max()
}

/// Fails while there's no desktop to ask about, such as when signed out.
pub fn sample() -> Result<Vec<Display>> {
    let (paths, modes) = query()?;
    let mut displays = Vec::new();
    for path in &paths {
        let rate = path.targetInfo.refreshRate;
        // SAFETY: without virtual modes, which weren't asked for, this is the plain index.
        let source = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
        let Some(mode) = modes.get(source) else { continue };
        if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE || rate.Denominator == 0 {
            continue;
        }
        // SAFETY: the type says it's the source variant.
        let source = unsafe { mode.Anonymous.sourceMode };
        let (Some((id, name)), Some(device)) = (monitor(path), output(path)) else { continue };
        displays.push(Display {
            id,
            name,
            width: source.width,
            height: source.height,
            hz: (f64::from(rate.Numerator) / f64::from(rate.Denominator)).round() as u32,
            device,
        });
    }
    Ok(displays)
}

fn query() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    loop {
        let (mut path_count, mut mode_count) = (0, 0);
        // SAFETY: valid out-pointers.
        let error = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if error != NO_ERROR {
            bail!("counting the displays failed: error {error}");
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        // SAFETY: both buffers hold as many items as the counts say.
        let error = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                null_mut(),
            )
        };
        match error {
            NO_ERROR => {
                paths.truncate(path_count as usize);
                modes.truncate(mode_count as usize);
                return Ok((paths, modes));
            }
            // A display was connected in between.
            ERROR_INSUFFICIENT_BUFFER => {}
            error => bail!("reading the displays failed: error {error}"),
        }
    }
}

fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// What Windows calls the output the monitor is on.
fn output(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    source.header.adapterId = path.sourceInfo.adapterId;
    source.header.id = path.sourceInfo.id;
    // SAFETY: the header gives the type and size of the struct it starts.
    let failed = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0;
    (!failed).then(|| text(&source.viewGdiDeviceName))
}

/// The monitor's ID and name.
fn monitor(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(String, String)> {
    let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    target.header.adapterId = path.targetInfo.adapterId;
    target.header.id = path.targetInfo.id;
    // SAFETY: the header gives the type and size of the struct it starts.
    if unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } != 0 {
        return None;
    }
    Some((text(&target.monitorDevicePath), text(&target.monitorFriendlyDeviceName)))
}
