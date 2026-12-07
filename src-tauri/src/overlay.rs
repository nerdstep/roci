//! The panel on the desktop, for as long as it's turned on.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::Result;
use medina::store;
use roci_core::overlay::{Corner, Overlay};
use serde::{Deserialize, Serialize};
use tauri::State;

const FILE: &str = "overlay.json";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// `None` while it's off.
    corner: Option<Corner>,
}

pub struct DesktopOverlay {
    /// What's shown, and where.
    shown: Mutex<Option<(Overlay, Corner)>>,
    file: PathBuf,
}

impl DesktopOverlay {
    /// Shows it if that's how it was left, as saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let overlay = Self { shown: Mutex::new(None), file };
        let Saved { corner } = store::load(&overlay.file);
        if let Err(e) = overlay.show(corner) {
            eprintln!("showing the overlay failed: {e:#}");
        }
        overlay
    }

    fn show(&self, corner: Option<Corner>) -> Result<()> {
        let mut shown = self.shown.lock().unwrap();
        // The old one goes first, so there are never two.
        *shown = None;
        if let Some(corner) = corner {
            *shown = Some((Overlay::start(corner)?, corner));
        }
        Ok(())
    }
}

/// The corner it's in. Null while it's off.
#[tauri::command(async)]
pub fn get_overlay(overlay: State<DesktopOverlay>) -> Option<Corner> {
    overlay.shown.lock().unwrap().as_ref().map(|(_, corner)| *corner)
}

/// Shows it in a corner, or turns it off.
#[tauri::command(async)]
pub fn set_overlay(overlay: State<DesktopOverlay>, corner: Option<Corner>) -> Result<(), String> {
    let result = overlay.show(corner).and_then(|()| store::save(&overlay.file, &Saved { corner }));
    result.map_err(|e| format!("{e:#}"))
}
