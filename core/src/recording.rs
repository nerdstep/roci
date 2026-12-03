//! A recording: one sample a second, and the moments the person said it was lagging.
//!
//! It's a text file with a line of JSON for each, written as it happens. If ROCI or the PC
//! crashes, everything up to the last line is still there.

use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    path::Path,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{samplers::wifi::Band, watchdog::Value};

/// About one second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tick {
    /// When it ended, since the start of the recording. Time asleep isn't counted.
    pub ms: u64,
    /// How much later than asked Windows let ROCI continue. Seconds mean that everything
    /// stood still.
    pub late_ms: u32,
    /// The share of all cores in use, from 0 to 1.
    pub cpu: f32,
    /// The share of its time that one core spent on drivers' interrupts. The highest of all
    /// cores.
    pub interrupts: f32,
    pub free_mb: u32,
    /// Times a program had to wait for its memory to be read from disk.
    pub page_reads: u32,
    /// How long a read or write took on average, on the slowest disk.
    pub disk_ms: f32,
    pub disk_kb: u32,
    pub received_kb: u32,
    pub sent_kb: u32,
    /// How busy the graphics card was, from 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<f32>,
    /// Mouse reports that came while it moved fast, and how many of them were followed by a
    /// skip.
    pub fast: u32,
    pub skipped: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band: Option<Band>,
    /// The app in front.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<String>,
    /// The app in front wasn't responding.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hung: bool,
    /// The busiest apps, most CPU first.
    pub apps: Vec<AppUse>,
    /// The app using the most memory, while there's little left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub biggest: Option<Biggest>,
    /// Settings that are worse than usual.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub worse: Vec<Worse>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppUse {
    pub title: String,
    /// Cores' worth of CPU time.
    pub cores: f32,
    /// What it read and wrote, from disk or elsewhere.
    pub io_kb: u32,
    /// Its share of the graphics card.
    pub gpu: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Biggest {
    pub title: String,
    pub mb: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worse {
    pub label: String,
    pub current: Value,
    pub normal: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// Goes up when older files can't be read the same way any more.
    pub version: u32,
    pub cores: u32,
    pub memory_mb: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Recording(Header),
    Tick(Tick),
    /// "It's lagging now", at this many ms.
    Mark(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub header: Header,
    pub ticks: Vec<Tick>,
    pub marks: Vec<u64>,
}

impl Recording {
    pub fn ms(&self) -> u64 {
        self.ticks.last().map_or(0, |t| t.ms)
    }
}

pub struct Writer(File);

impl Writer {
    pub fn create(file: &Path, header: Header) -> Result<Self> {
        let mut writer = Self(File::create_new(file).context("creating the recording")?);
        writer.line(&Line::Recording(header))?;
        Ok(writer)
    }

    pub fn tick(&mut self, tick: Tick) -> Result<()> {
        self.line(&Line::Tick(tick))
    }

    pub fn mark(&mut self, ms: u64) -> Result<()> {
        self.line(&Line::Mark(ms))
    }

    fn line(&mut self, line: &Line) -> Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.0.write_all(&text).context("writing to the recording")
    }
}

pub fn read(file: &Path) -> Result<Recording> {
    let mut lines = BufReader::new(File::open(file)?).lines();
    let first = lines.next().context("the recording is empty")??;
    let Line::Recording(header) = serde_json::from_str(&first)? else {
        anyhow::bail!("not a recording");
    };
    let mut recording = Recording { header, ticks: Vec::new(), marks: Vec::new() };
    for line in lines {
        // A crash can leave half a line at the end.
        match line.map(|l| serde_json::from_str(&l)) {
            Ok(Ok(Line::Tick(tick))) => recording.ticks.push(tick),
            Ok(Ok(Line::Mark(ms))) => recording.marks.push(ms),
            _ => break,
        }
    }
    Ok(recording)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_crash_while_writing() {
        let file = std::env::temp_dir().join(format!("roci-test-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let header = Header { version: 1, cores: 8, memory_mb: 16_000 };
        let tick = Tick {
            ms: 1000,
            cpu: 0.5,
            apps: vec![AppUse { title: "App".into(), cores: 1.0, io_kb: 2, gpu: 0.5 }],
            worse: vec![Worse {
                label: "M1".into(),
                current: Value::RefreshRate(60),
                normal: Value::RefreshRate(144),
            }],
            ..Tick::default()
        };
        let mut writer = Writer::create(&file, header).unwrap();
        writer.mark(0).unwrap();
        writer.tick(tick.clone()).unwrap();
        writer.0.write_all(br#"{"tick":{"ms":20"#).unwrap();
        assert!(Writer::create(&file, header).is_err(), "it should never overwrite one");

        let recording = read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(recording, Recording { header, ticks: vec![tick], marks: vec![0] });
        assert_eq!(recording.ms(), 1000);
    }
}
