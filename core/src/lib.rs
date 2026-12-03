//! ROCI's samplers and detectors. Nothing here depends on the desktop app.
//!
//! Samplers make the Windows calls and return plain data. `busy`, `skips`,
//! `services` and `watchdog` are ordinary code over that data, so their tests need no real
//! hardware. `process` looks into, and stops, one process at a time.

pub mod busy;
pub mod process;
pub mod samplers;
pub mod services;
pub mod skips;
pub mod watchdog;
