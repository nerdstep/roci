//! The Services screen's commands.

use anyhow::{Context, Result, bail};
use roci_core::{
    process,
    samplers::{
        ports,
        processes::{self, Id},
    },
    services::{self, Service},
};
use serde::Serialize;

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct ServiceInfo {
    /// Process ID and start time, as text: the start time is too big for a JS number.
    id: String,
    pid: u32,
    /// The runtime, such as `node`.
    runtime: String,
    /// What it runs, such as `vite`.
    label: Option<String>,
    listening: Vec<u16>,
    folder: Option<String>,
    /// Milliseconds since 1970.
    started: i64,
    private_bytes: u64,
    /// How many processes it started that are still running.
    descendants: usize,
}

pub fn key(id: Id) -> String {
    format!("{}-{}", id.pid, id.created)
}

/// Windows file times count 100 ns units from 1601.
fn unix_ms(file_time: i64) -> i64 {
    file_time / 10_000 - 11_644_473_600_000
}

fn find() -> Result<Vec<Service>> {
    Ok(services::find(&processes::sample()?, &ports::sample()?))
}

impl From<Service> for ServiceInfo {
    fn from(s: Service) -> Self {
        Self {
            id: key(s.id),
            pid: s.id.pid,
            label: process::command_line(s.id).and_then(|c| services::label(&c)),
            folder: process::working_folder(s.id).map(|f| f.display().to_string()),
            started: unix_ms(s.id.created),
            runtime: s.name,
            listening: s.listening,
            private_bytes: s.private_bytes,
            descendants: s.descendants.len(),
        }
    }
}

#[tauri::command(async)]
pub fn list_services() -> Result<Vec<ServiceInfo>, String> {
    let found = find().map_err(|e| format!("{e:#}"))?;
    Ok(found.into_iter().map(ServiceInfo::from).collect())
}

/// Stops a service from the list, and everything it started.
#[tauri::command(async)]
pub fn stop_service(id: String) -> Result<(), String> {
    stop(&id).map_err(|e| format!("{e:#}"))
}

fn stop(id: &str) -> Result<()> {
    // Looked up again, so only a dev service can be stopped, with what it has started by now.
    let found = find()?;
    let service = found.iter().find(|s| key(s.id) == id).context("It has already stopped.")?;
    // The service first, so it can't restart the others.
    let all = std::iter::once(&service.id).chain(&service.descendants);
    let failed: Vec<String> =
        all.filter_map(|&id| process::stop(id).err()).map(|e| format!("{e:#}")).collect();
    if !failed.is_empty() {
        bail!("{}", failed.join(". "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_times() {
        assert_eq!(unix_ms(116_444_736_000_000_000), 0);
        assert_eq!(unix_ms(116_444_736_010_000_000), 1000);
    }
}
