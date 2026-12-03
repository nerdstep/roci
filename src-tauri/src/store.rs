//! Small JSON files in the app's data folder.

use std::{fs, path::Path};

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};

/// The saved value, or the default one if there's none or it can't be read.
pub fn load<T: DeserializeOwned + Default>(file: &Path) -> T {
    let Ok(saved) = fs::read(file) else { return T::default() }; // the first run
    serde_json::from_slice(&saved).unwrap_or_else(|e| {
        eprintln!("{} can't be read, so ROCI starts over: {e}", file.display());
        T::default()
    })
}

pub fn save(file: &Path, value: &impl Serialize) -> Result<()> {
    // Through a second file, so a crash can't leave half of one.
    let new = file.with_extension("new");
    fs::write(&new, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&new, file).context("replacing the old file")
}
