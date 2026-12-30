//! The calendar Nacre writes itself: events added in the control centre, one small iCalendar file.
//!
//! The file a person points `calendarFile` at is only ever read. This one is separate, so adding an event needs no
//! setup and cannot damage a calendar another program owns.
use crate::{paths::Paths, Result};
use chrono::{NaiveDate, NaiveTime, Utc};
use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const LIMIT: usize = 2_000_000;
const EVENTS: usize = 500;
const BEGIN: &str = "BEGIN:VEVENT";
const END: &str = "END:VEVENT";

pub fn file(paths: &Paths) -> PathBuf {
    paths.share.join("calendar.ics")
}

/// An event as a person types it: no time means the whole day.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub title: String,
    pub day: NaiveDate,
    pub time: Option<NaiveTime>,
}
impl Draft {
    pub fn parse(title: &str, day: &str, time: Option<&str>) -> Result<Self> {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || title.chars().count() > 180 || title.chars().any(char::is_control) {
            return Err("An event needs a title of at most 180 characters".into());
        }
        Ok(Self {
            title,
            day: NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| "Invalid event date")?,
            time: time
                .map(|time| NaiveTime::parse_from_str(time, "%H:%M"))
                .transpose()
                .map_err(|_| "Invalid event time")?,
        })
    }
    fn lines(&self) -> String {
        let start = match self.time {
            // A time without a zone is local time wherever the computer is, as a wall calendar is.
            Some(time) => format!(
                "DTSTART:{}T{}",
                self.day.format("%Y%m%d"),
                time.format("%H%M%S")
            ),
            None => format!("DTSTART;VALUE=DATE:{}", self.day.format("%Y%m%d")),
        };
        let title = self
            .title
            .replace('\\', "\\\\")
            .replace(';', "\\;")
            .replace(',', "\\,");
        format!("{start}\r\nSUMMARY:{title}\r\n")
    }
}

fn read(path: &Path) -> Result<String> {
    match fs::metadata(path) {
        Ok(meta) if !meta.is_file() => return Err("Calendar must be a regular file".into()),
        Ok(meta) if meta.len() > LIMIT as u64 => return Err("Calendar is full".into()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Nacre//Calendar//EN\r\nEND:VCALENDAR\r\n"
                .into(),
        ),
        Err(error) => return Err(error.into()),
    }
    let text = fs::read_to_string(path)?;
    if !text.contains("END:VCALENDAR") || text.matches(BEGIN).count() != text.matches(END).count() {
        return Err("The calendar file is damaged; it was left as it is".into());
    }
    Ok(text)
}
fn write(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().ok_or("Invalid calendar path")?;
    fs::create_dir_all(dir)?;
    let temporary = dir.join(format!(".calendar-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
/// The byte range of the event with this id, its line ending included.
fn find(text: &str, id: &str) -> Option<std::ops::Range<usize>> {
    let mut from = 0;
    while let Some(at) = text[from..].find(BEGIN) {
        let start = from + at;
        let mut end = start + text[start..].find(END)? + END.len();
        if text[start..end]
            .lines()
            .any(|line| line.trim_end().strip_prefix("UID:") == Some(id))
        {
            end += text[end..].len() - text[end..].trim_start_matches(['\r', '\n']).len();
            return Some(start..end);
        }
        from = end;
    }
    None
}
/// Adds an event, or changes the one with `id`. Returns its id.
pub fn save(path: &Path, id: Option<&str>, draft: &Draft) -> Result<String> {
    let mut text = read(path)?;
    let uid = match id {
        Some(id) => {
            let range = find(&text, id).ok_or("That event is no longer in the calendar")?;
            // Keeps what another program may have added, except the end, which belonged to the old start.
            let mut kept = String::new();
            let mut dropping = false;
            for line in text[range.clone()].lines().map(str::trim_end) {
                if !line.starts_with([' ', '\t']) {
                    dropping = ["DTSTART", "DTEND", "DURATION", "SUMMARY", BEGIN, END]
                        .iter()
                        .any(|name| line.starts_with(name));
                }
                if !dropping && !line.is_empty() {
                    kept.push_str(line);
                    kept.push_str("\r\n");
                }
            }
            text.replace_range(
                range,
                &format!("{BEGIN}\r\n{kept}{}{END}\r\n", draft.lines()),
            );
            id.to_owned()
        }
        None => {
            if text.matches(BEGIN).count() >= EVENTS {
                return Err("Calendar is full".into());
            }
            let uid = uuid::Uuid::new_v4().to_string();
            let at = text.rfind("END:VCALENDAR").ok_or("Invalid calendar file")?;
            text.insert_str(
                at,
                &format!(
                    "{BEGIN}\r\nUID:{uid}\r\nDTSTAMP:{}\r\n{}{END}\r\n",
                    Utc::now().format("%Y%m%dT%H%M%SZ"),
                    draft.lines()
                ),
            );
            uid
        }
    };
    if text.len() > LIMIT {
        return Err("Calendar is full".into());
    }
    write(path, &text)?;
    Ok(uid)
}
pub fn delete(path: &Path, id: &str) -> Result<()> {
    let mut text = read(path)?;
    let range = find(&text, id).ok_or("That event is no longer in the calendar")?;
    text.replace_range(range, "");
    write(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draft(title: &str, day: &str, time: Option<&str>) -> Draft {
        Draft::parse(title, day, time).unwrap()
    }
    #[test]
    fn events_are_added_changed_and_deleted() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("nacre/calendar.ics");
        let dentist = save(
            &path,
            None,
            &draft(" Dentist,  bring card ", "2027-01-15", Some("09:30")),
        )
        .unwrap();
        let birthday = save(&path, None, &draft("Birthday", "2027-01-16", None)).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("DTSTART:20270115T093000\r\nSUMMARY:Dentist\\, bring card\r\n"));
        assert!(text.contains("DTSTART;VALUE=DATE:20270116\r\nSUMMARY:Birthday\r\n"));
        // Another program's fields survive a change; the old end does not.
        fs::write(
            &path,
            text.replace(
                "SUMMARY:Birthday",
                "DTEND;VALUE=DATE:20270117\r\nLOCATION:Home,\r\n  upstairs\r\nSUMMARY:Birthday",
            ),
        )
        .unwrap();
        assert_eq!(
            save(
                &path,
                Some(&birthday),
                &draft("Party", "2027-01-17", Some("18:00"))
            )
            .unwrap(),
            birthday
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("LOCATION:Home,\r\n  upstairs\r\n"));
        assert!(text.contains("DTSTART:20270117T180000\r\nSUMMARY:Party\r\nEND:VEVENT"));
        assert!(!text.contains("DTEND") && !text.contains("Birthday"));
        delete(&path, &dentist).unwrap();
        assert!(delete(&path, &dentist).is_err());
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches(BEGIN).count(), 1);
        assert!(text.ends_with("END:VEVENT\r\nEND:VCALENDAR\r\n"));
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
    #[test]
    fn bad_input_and_a_damaged_file_change_nothing() {
        for (title, day, time) in [
            ("  ", "2027-01-15", None),
            ("A", "2027-02-30", None),
            ("A", "2027-01-15", Some("25:00")),
        ] {
            assert!(Draft::parse(title, day, time).is_err());
        }
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("calendar.ics");
        fs::write(&path, "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\n").unwrap();
        assert!(save(&path, None, &draft("A", "2027-01-15", None)).is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\n"
        );
    }
}
