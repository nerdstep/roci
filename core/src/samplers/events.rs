//! Reads Windows' event logs. Those that matter here are open to everyone.

use std::mem::size_of_val;

use anyhow::{Result, bail};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, GetLastError},
    System::EventLog::{
        EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
        EvtRender, EvtRenderEventXml,
    },
};

/// More than this says as much as this.
const MOST: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Milliseconds since 1970.
    pub at: i64,
    data: Vec<(String, String)>,
}

impl Event {
    /// A value by its name, or by its place in events that don't name them.
    pub fn get(&self, name: &str, place: usize) -> Option<&str> {
        let named = self.data.iter().find(|(n, _)| n == name);
        let value = named.or_else(|| self.data.get(place).filter(|(n, _)| n.is_empty()));
        value.map(|(_, text)| text.as_str()).filter(|text| !text.is_empty())
    }
}

#[cfg(test)]
impl Event {
    pub fn with(at: i64, data: &[(&str, &str)]) -> Self {
        let data = data.iter().map(|&(name, text)| (name.into(), text.into())).collect();
        Self { at, data }
    }
}

struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open.
        unsafe { EvtClose(self.0) };
    }
}

/// A source's events with this ID, the newest first.
pub fn read(log: &str, source: &str, id: u32, days: u32) -> Result<Vec<Event>> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let ms = u64::from(days) * 24 * 3_600_000;
    let filter = format!(
        "*[System[Provider[@Name='{source}'] and EventID={id} and \
         TimeCreated[timediff(@SystemTime) <= {ms}]]]"
    );
    let flags = EvtQueryChannelPath | EvtQueryReverseDirection;
    // SAFETY: both texts end with a 0.
    let query = unsafe { EvtQuery(0, wide(log).as_ptr(), wide(&filter).as_ptr(), flags) };
    if query == 0 {
        bail!("reading the {log} log failed: {}", std::io::Error::last_os_error());
    }
    let query = Handle(query);
    let mut events = Vec::new();
    let mut buffer = vec![0u16; 8 * 1024];
    while events.len() < MOST {
        let mut batch = [0; 64];
        let mut count = 0;
        // SAFETY: `batch` has room for as many handles as it says.
        let ok = unsafe {
            EvtNext(query.0, batch.len() as u32, batch.as_mut_ptr(), u32::MAX, 0, &mut count)
        };
        if ok == 0 {
            // SAFETY: no arguments.
            match unsafe { GetLastError() } {
                ERROR_NO_MORE_ITEMS => break,
                error => bail!("reading the {log} log failed: error {error}"),
            }
        }
        let batch: Vec<Handle> = batch[..count as usize].iter().map(|&h| Handle(h)).collect();
        events.extend(batch.iter().filter_map(|event| parse(&xml(event, &mut buffer)?)));
    }
    Ok(events)
}

fn xml(event: &Handle, buffer: &mut Vec<u16>) -> Option<String> {
    loop {
        let (mut used, mut count) = (0, 0);
        let bytes = size_of_val(&buffer[..]) as u32;
        // SAFETY: an open event, and `buffer` is writable for `bytes` bytes.
        let ok = unsafe {
            let to = buffer.as_mut_ptr().cast();
            EvtRender(0, event.0, EvtRenderEventXml, bytes, to, &mut used, &mut count)
        };
        if ok != 0 {
            let text = &buffer[..used as usize / 2];
            return Some(String::from_utf16_lossy(text).trim_end_matches('\0').into());
        }
        // SAFETY: no arguments.
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        buffer.resize(used as usize / 2 + 1, 0);
    }
}

/// Windows writes these itself, always in the same form.
fn parse(xml: &str) -> Option<Event> {
    let time = xml.split_once("SystemTime='")?.1.split('\'').next()?;
    let mut data = Vec::new();
    for part in xml.split("<Data").skip(1) {
        let (tag, rest) = part.split_once('>')?;
        let name = tag.split_once("Name='").and_then(|(_, n)| n.split('\'').next());
        // An empty one has no end of its own.
        let text = if tag.ends_with('/') { "" } else { rest.split("</Data>").next()? };
        data.push((name.unwrap_or_default().to_string(), unescape(text)));
    }
    Some(Event { at: unix_ms(time)?, data })
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// From a time such as `2026-11-30T02:19:21.4578043Z`, which is in UTC.
fn unix_ms(time: &str) -> Option<i64> {
    let mut parts = time.split(['-', 'T', ':', '.', 'Z']).map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    // Counts years from March, so a leap day comes last.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let leap_days = year / 4 - year / 100 + year / 400;
    let days = year * 365 + leap_days + (month * 153 + 2) / 5 + day - 1 - 719_468;
    Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(unix_ms("1970-01-01T00:00:00.0Z"), Some(0));
        assert_eq!(unix_ms("2000-02-29T12:00:00Z"), Some(951_825_600_000));
        assert_eq!(unix_ms("2026-11-30T02:19:21.4578043Z"), Some(1_796_005_161_000));
        assert_eq!(unix_ms("soon"), None);
    }

    #[test]
    fn an_event() {
        let xml = "<Event><System><TimeCreated SystemTime='1970-01-01T00:00:01.5Z'/></System>\
                   <EventData><Data Name='AppName'>a&amp;b.exe</Data><Data Name='Empty'></Data>\
                   <Data Name='None'/><Data>third</Data></EventData></Event>";
        let event = parse(xml).unwrap();
        assert_eq!(event.at, 1000);
        assert_eq!(event.get("AppName", 9), Some("a&b.exe"));
        assert_eq!((event.get("Empty", 9), event.get("None", 9)), (None, None));
        assert_eq!(event.get("Missing", 3), Some("third"));
        assert_eq!(event.get("Missing", 0), None, "a named value isn't there by place");
    }

    #[test]
    fn this_pc_has_a_log() {
        // The log's own service says so each time Windows starts.
        let events = read("System", "EventLog", 6005, 3650).unwrap();
        assert!(events.is_sorted_by(|a, b| a.at >= b.at));
        assert!(read("No such log", "x", 1, 1).is_err());
    }
}
