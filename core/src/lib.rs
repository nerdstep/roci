//! ROCI's samplers and detectors. Nothing here depends on the desktop app.
//!
//! Samplers make the Windows calls and return plain data. `busy`, `findings`,
//! `services`, `skips` and `watchdog` are ordinary code over that data, so their tests need no
//! real hardware. `recorder` puts the samples of a recording together, and `recording` is the
//! file. `process` looks into, and stops, one process at a time.

pub mod busy;
pub mod findings;
pub mod process;
pub mod recorder;
pub mod recording;
pub mod samplers;
pub mod services;
pub mod skips;
pub mod watchdog;
