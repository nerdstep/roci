//! ROCI's samplers and detectors. Nothing here depends on the desktop app.
//!
//! Samplers make the Windows calls and return plain data. `busy`, `disks`, `findings`, `limits`,
//! `services`, `skips` and `watchdog` are ordinary code over that data, so their tests need no
//! real hardware. `meter` turns counters into what's happening now, `recorder` puts a recording
//! together, and `recording` is the file. `process` looks into, and stops, one process at a time.

pub mod busy;
pub mod changes;
pub mod disks;
pub mod findings;
pub mod limits;
pub mod meter;
pub mod overlay;
pub mod process;
pub mod recorder;
pub mod recording;
pub mod report;
pub mod samplers;
pub mod services;
pub mod skips;
pub mod startup;
pub mod watchdog;
