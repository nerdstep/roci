//! Whether Windows saves power or goes for speed.

use serde::{Deserialize, Serialize};
use windows_registry::LOCAL_MACHINE;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerMode {
    Saving,
    Balanced,
    Performance,
}

/// `None` on battery, where saving power is what it should do.
pub fn sample() -> Option<PowerMode> {
    const SCHEMES: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
    const ON_BATTERY: u8 = 0;
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a valid out-pointer.
    let known = unsafe { GetSystemPowerStatus(&mut status) } != 0;
    if known && status.ACLineStatus == ON_BATTERY {
        return None;
    }
    let schemes = LOCAL_MACHINE.open(SCHEMES).ok()?;
    let plan = schemes.get_string("ActivePowerScheme").ok()?;
    // The "Power mode" in Settings, which goes on top of the plan. Not every PC has it.
    let on_top = schemes.get_string("ActiveOverlayAcPowerScheme").unwrap_or_default();
    // The flag is for the energy saver, which can be on while plugged in too.
    Some(mode(&plan, &on_top, known && status.SystemStatusFlag == 1))
}

fn mode(plan: &str, on_top: &str, energy_saver: bool) -> PowerMode {
    let is = |id: &str, known: &str| id.trim_matches(['{', '}']).eq_ignore_ascii_case(known);
    let saving = is(plan, "a1841308-3541-4fab-bc81-f71556f20b4a")
        || is(on_top, "961cc777-2547-4f9d-8174-7d86181b8a7a");
    let fast = is(plan, "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")
        || is(plan, "e9a42b02-d5df-448d-aa00-03f14749eb61")
        || is(on_top, "ded574b5-45a0-4f42-8737-46345c09c238");
    match (saving || energy_saver, fast) {
        (true, _) => PowerMode::Saving,
        (_, true) => PowerMode::Performance,
        _ => PowerMode::Balanced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        let balanced = "381b4222-f694-41f0-9685-ff5bb260df2e";
        let none = "00000000-0000-0000-0000-000000000000";
        assert_eq!(mode(balanced, none, false), PowerMode::Balanced);
        assert_eq!(mode("a maker's own plan", "", false), PowerMode::Balanced);
        assert_eq!(mode(balanced, none, true), PowerMode::Saving);
        let efficiency = "961CC777-2547-4F9D-8174-7D86181B8A7A";
        assert_eq!(mode(balanced, efficiency, false), PowerMode::Saving);
        let high = "{8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c}";
        assert_eq!(mode(high, none, false), PowerMode::Performance);
    }
}
