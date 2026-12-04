//! The Startup page's commands.

use std::process::Command;

use anyhow::{Context, Result};
use roci_core::{
    samplers::processes,
    startup::{self, StartupApp},
};
use serde::Serialize;

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct StartupInfo {
    key: String,
    title: String,
    maker: Option<String>,
    on: bool,
    /// What its running processes have used. `None` if that can't be told apart from others.
    cost: Option<CostInfo>,
}

#[derive(Serialize)]
struct CostInfo {
    processes: usize,
    cpu_ms: u64,
    private_bytes: u64,
    /// How long the oldest of them has run.
    running_ms: u64,
}

fn find() -> Result<Vec<StartupApp>> {
    Ok(startup::find(&processes::sample()?))
}

#[tauri::command(async)]
pub fn list_startup() -> Result<Vec<StartupInfo>, String> {
    let apps = find().map_err(|e| format!("{e:#}"))?;
    let info = apps.into_iter().map(|a| StartupInfo {
        key: a.key,
        title: a.title,
        maker: a.maker,
        on: a.on,
        cost: a.cost.map(|c| CostInfo {
            processes: c.processes,
            cpu_ms: c.cpu_ms,
            private_bytes: c.private_bytes,
            running_ms: c.running_ms,
        }),
    });
    Ok(info.collect())
}

/// Opens a web search about an app from the list, in the person's own browser.
#[tauri::command(async)]
pub fn search_startup_app(key: String) -> Result<(), String> {
    search(&key).map_err(|e| format!("{e:#}"))
}

fn search(key: &str) -> Result<()> {
    let apps = find()?;
    let app = apps.iter().find(|a| a.key == key).context("It isn't there any more.")?;
    open(&search_url(&app.title, app.maker.as_deref()))
}

/// Opens the page of Windows' Settings where apps can be turned off and on.
#[tauri::command(async)]
pub fn open_startup_settings() -> Result<(), String> {
    open("ms-settings:startupapps").map_err(|e| format!("{e:#}"))
}

/// Opens a link with whatever Windows opens it with.
fn open(url: &str) -> Result<()> {
    let mut command = Command::new("rundll32.exe");
    command.args(["url.dll,FileProtocolHandler", url]).spawn().context("opening it failed")?;
    Ok(())
}

/// Only the app's name and maker go into it.
fn search_url(title: &str, maker: Option<&str>) -> String {
    let maker = maker.unwrap_or_default();
    let mut url = String::from("https://www.google.com/search?q=");
    let terms = format!("{title} {maker} what is it and does it need to start with Windows");
    for (i, word) in terms.split_whitespace().enumerate() {
        if i > 0 {
            url.push('+');
        }
        for byte in word.bytes() {
            if byte.is_ascii_alphanumeric() {
                url.push(byte.into());
            } else {
                url.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches() {
        assert_eq!(
            search_url("A&B \"x\" é", Some("Co, Inc.")),
            "https://www.google.com/search?q=A%26B+%22x%22+%C3%A9+Co%2C+Inc%2E\
             +what+is+it+and+does+it+need+to+start+with+Windows"
        );
    }
}
