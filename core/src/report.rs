//! A report to send to someone who helps with the PC: a person, or their AI assistant.
//!
//! It's one HTML file without scripts, so any browser shows it, and it reads well as text too.

use std::fmt::Write;

use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Local time.
    pub created: String,
    /// ROCI's version.
    pub version: String,
    /// What the person says is wrong, in their own words.
    pub problem: String,
    /// The most important first. Empty when nothing is.
    pub stands_out: Vec<String>,
    pub sections: Vec<Section>,
    /// How to read it, and what it doesn't cover.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Section {
    pub title: String,
    /// What the numbers mean.
    pub about: String,
    /// Empty when the first column names each row.
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    /// Shown instead when there are no rows.
    pub empty: String,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub cells: Vec<String>,
    /// It's worth a look.
    pub check: bool,
}

impl Section {
    pub fn new(title: &str, about: &str, columns: &[&str]) -> Self {
        Self {
            title: title.into(),
            about: about.into(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            ..Self::default()
        }
    }

    pub fn row<const N: usize>(&mut self, check: bool, cells: [String; N]) {
        self.rows.push(Row { cells: cells.into(), check });
    }
}

const STYLE: &str = "\
:root { color-scheme: light dark; }
body { font: 15px/1.5 system-ui, sans-serif; max-width: 60rem; margin: 2rem auto; padding: 0 1rem; }
h1 { margin-bottom: 0; } h2 { margin: 2rem 0 .25rem; }
.about { margin: 0 0 .5rem; opacity: .7; }
.problem { white-space: pre-wrap; border-left: 4px solid #f0833f; padding: .25rem 1rem; }
table { border-collapse: collapse; width: 100%; }
th, td { text-align: left; vertical-align: top; padding: .35rem .75rem .35rem 0; \
border-bottom: 1px solid #8884; overflow-wrap: anywhere; }
th { font-weight: 600; } tbody th { font-weight: 400; }
.check, .check th { font-weight: 600; }
";

pub fn html(report: &Report) -> String {
    let mut page = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width\">\n\
         <title>ROCI report, {created}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n\
         <h1>PC report</h1>\n<p class=\"about\">Made by ROCI {version} on {created}.</p>\n",
        created = escape(&report.created),
        version = escape(&report.version),
    );
    page += "<h2>What’s wrong</h2>\n";
    match report.problem.trim() {
        "" => page += "<p>They didn’t say.</p>\n",
        problem => add(&mut page, "p class=\"problem\"", "p", problem),
    }
    page += "<h2>What stands out</h2>\n";
    if report.stands_out.is_empty() {
        page += "<p>Nothing that ROCI checks for.</p>\n";
    } else {
        list(&mut page, &report.stands_out);
    }
    for section in &report.sections {
        add_section(&mut page, section);
    }
    page += "<h2>About this report</h2>\n";
    list(&mut page, &report.notes);
    page += "</body>\n</html>\n";
    page
}

fn add(page: &mut String, open: &str, close: &str, text: &str) {
    let _ = writeln!(page, "<{open}>{}</{close}>", escape(text)); // a String takes everything
}

fn list(page: &mut String, items: &[String]) {
    *page += "<ul>\n";
    items.iter().for_each(|item| add(page, "li", "li", item));
    *page += "</ul>\n";
}

fn add_section(page: &mut String, section: &Section) {
    add(page, "h2", "h2", &section.title);
    if !section.about.is_empty() {
        add(page, "p class=\"about\"", "p", &section.about);
    }
    if section.rows.is_empty() {
        return add(page, "p", "p", &section.empty);
    }
    *page += "<table>\n";
    if !section.columns.is_empty() {
        *page += "<thead>\n<tr>\n";
        section.columns.iter().for_each(|column| add(page, "th scope=\"col\"", "th", column));
        *page += "</tr>\n</thead>\n";
    }
    *page += "<tbody>\n";
    for row in &section.rows {
        *page += if row.check { "<tr class=\"check\">\n" } else { "<tr>\n" };
        for (n, cell) in row.cells.iter().enumerate() {
            match n {
                // A sign too, since text alone loses the bold.
                0 if row.check => add(page, "th scope=\"row\"", "th", &format!("⚠ {cell}")),
                0 => add(page, "th scope=\"row\"", "th", cell),
                _ => add(page, "td", "td", cell),
            }
        }
        *page += "</tr>\n";
    }
    *page += "</tbody>\n</table>\n";
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A moment in milliseconds since 1970 as local time, such as `2026-12-03 17:41`. The same
/// order everywhere, since the reader may be in another country.
pub fn local_time(ms: i64) -> String {
    // Windows file times count 100 ns units from 1601.
    let time = (ms + 11_644_473_600_000) * 10_000;
    let time = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: valid pointers. Without a time zone, it's the PC's own.
    unsafe {
        FileTimeToSystemTime(&time, &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local);
    }
    let SYSTEMTIME { wYear, wMonth, wDay, wHour, wMinute, .. } = local;
    format!("{wYear}-{wMonth:02}-{wDay:02} {wHour:02}:{wMinute:02}")
}

/// Such as `3 days 4 h`, `4 h 48 min` or `12 min`.
pub fn duration(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) if minutes == 0 => "under 1 min".into(),
        (0, 0) => format!("{minutes} min"),
        (0, _) => format!("{hours} h {minutes} min"),
        (1, _) => format!("1 day {hours} h"),
        _ => format!("{days} days {hours} h"),
    }
}

/// Such as `640 MB` or `14.6 GB`.
pub fn size(bytes: u64) -> String {
    let mb = bytes >> 20;
    if mb < 1000 { format!("{mb} MB") } else { format!("{:.1} GB", mb as f64 / 1024.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_and_programs_say_cannot_break_the_page() {
        let mut section = Section::new("Apps & more", "", &["App", "Memory"]);
        section.row(true, ["<script>x</script>".into(), "1 GB".into()]);
        section.row(false, ["B".into(), "\"2\" GB".into()]);
        let report = Report {
            problem: "It's slow.\n</p><b>help</b>".into(),
            stands_out: vec!["A < B".into()],
            sections: vec![section, Section { empty: "None.".into(), ..Section::default() }],
            notes: vec!["Note".into()],
            ..Report::default()
        };
        let page = html(&report);
        assert!(!page.contains("<script") && !page.contains("<b>"));
        assert!(page.contains("<p class=\"problem\">It's slow.\n&lt;/p&gt;&lt;b&gt;help"));
        assert!(page.contains("<th scope=\"row\">⚠ &lt;script&gt;x&lt;/script&gt;</th>"));
        assert!(page.contains("<td>&quot;2&quot; GB</td>") && page.contains("<li>A &lt; B</li>"));
        assert!(page.contains("<h2>Apps &amp; more</h2>") && page.contains("<p>None.</p>"));
        let count = |tag: &str| page.matches(tag).count();
        assert_eq!((count("<tr"), count("</tr>")), (3, 3));
    }

    #[test]
    fn says_so_when_there_is_nothing() {
        let page = html(&Report::default());
        assert!(
            page.contains("They didn’t say.") && page.contains("Nothing that ROCI checks for.")
        );
    }

    #[test]
    fn amounts() {
        const MINUTE: u64 = 60_000;
        assert_eq!(duration(59_000), "under 1 min");
        assert_eq!(duration(288 * MINUTE), "4 h 48 min");
        assert_eq!(duration(25 * 60 * MINUTE), "1 day 1 h");
        assert_eq!(duration(100 * 60 * MINUTE), "4 days 4 h");
        assert_eq!((size(640 << 20), size(3 << 29)), ("640 MB".into(), "1.5 GB".into()));
        // The time zone is the PC's, so only the form can be checked.
        let time = local_time(1_796_348_485_607);
        assert!(time.starts_with("2026-12-0") && time.len() == 16, "{time}");
    }
}
