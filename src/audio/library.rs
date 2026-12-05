//! The recordings folder: what is in it, newest first, with enough about
//! each file to list and search it, plus renaming and moving to the trash.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

use super::decode;
use super::wav;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub modified: SystemTime,
    pub bytes: u64,
    /// Seconds, when the header says (WAV files; others show their size).
    pub seconds: Option<u64>,
    /// The transcript's text, lower-cased, for search.
    pub transcript: Option<String>,
}

/// The default folder: Documents/Hush (or ~/Hush without a Documents folder).
pub fn default_folder() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)?;
    let docs = home.join("Documents");
    Some(if docs.is_dir() { docs.join("Hush") } else { home.join("Hush") })
}

/// Lists the audio files in `folder`, newest first. Recordings Hush was
/// still writing when it stopped (a `.recording` marker beside them) are
/// repaired first; their names come back in the second list.
pub fn scan(folder: &Path) -> (Vec<Entry>, Vec<String>) {
    let mut repaired = Vec::new();
    let Ok(dir) = std::fs::read_dir(folder) else { return (Vec::new(), repaired) };
    let mut entries = Vec::new();
    for item in dir.filter_map(|e| e.ok()) {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            // `.<name>.recording`: a take cut short.
            if let Some(rec) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".recording")) {
                let rec_path = folder.join(rec);
                if rec_path.is_file() && wav::repair(&rec_path).is_ok() {
                    repaired.push(rec.to_string());
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
            continue;
        }
        if !decode::is_audio(&path) {
            continue;
        }
        let Ok(meta) = item.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        entries.push(path);
    }
    let mut out: Vec<Entry> = entries.into_iter().filter_map(|p| entry(&p)).collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    (out, repaired)
}

pub fn entry(path: &Path) -> Option<Entry> {
    let meta = std::fs::metadata(path).ok()?;
    let seconds =
        decode::is_wav(path).then(|| wav::peek(path).ok().map(|i| i.frames() / i.rate.max(1) as u64)).flatten();
    Some(Entry {
        name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        path: path.to_owned(),
        modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        bytes: meta.len(),
        seconds,
        transcript: super::transcribe::text_of(path).map(|t| t.to_lowercase()),
    })
}

impl Entry {
    /// Whether the name or what was said matches every word of `query`.
    pub fn matches(&self, query: &str) -> bool {
        let name = self.name.to_lowercase();
        query.split_whitespace().all(|w| {
            let w = w.to_lowercase();
            name.contains(&w) || self.transcript.as_ref().is_some_and(|t| t.contains(&w))
        })
    }
}

/// Renames a recording within its folder, keeping its extension, and moves
/// its transcript along. Returns the new path.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf> {
    let name = new_name.trim();
    if name.is_empty() {
        bail!("A name can't be empty");
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) || name.starts_with('.') {
        bail!("Names can't contain / \\ : * ? \" < > | or start with a dot");
    }
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let to = path.with_file_name(if ext.is_empty() { name.to_string() } else { format!("{name}.{ext}") });
    if to == path {
        return Ok(to);
    }
    if to.exists() {
        bail!("There's already a recording called {name}");
    }
    std::fs::rename(path, &to).with_context(|| format!("Couldn't rename {}", path.display()))?;
    super::transcribe::rename(path, &to);
    Ok(to)
}

/// Moves a recording to the Recycle Bin / Trash, and forgets its transcript.
pub fn trash(path: &Path) -> Result<()> {
    trash::delete(path).with_context(|| format!("Couldn't move {} to the trash", path.display()))?;
    super::transcribe::forget(path);
    Ok(())
}

/// A free name in `folder` for a new take, from the naming pattern.
pub fn new_take_path(folder: &Path, pattern: Naming, now: SystemTime) -> PathBuf {
    let base = match pattern {
        Naming::DateTime => stamp(now, false),
        Naming::Numbered => "Recording".to_string(),
        Naming::Words => stamp(now, true),
    };
    let numbered = pattern == Naming::Numbered;
    for n in 1.. {
        let name = if numbered {
            format!("{base} {n}")
        } else if n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        let path = folder.join(format!("{name}.wav"));
        if !path.exists() {
            return path;
        }
    }
    unreachable!()
}

/// How new takes are named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naming {
    /// "2026-12-05 14.32"
    DateTime,
    /// "Recording 1", "Recording 2"…
    Numbered,
    /// "Dec 5 14.32"
    Words,
}

impl Naming {
    pub const ALL: [Naming; 3] = [Naming::DateTime, Naming::Words, Naming::Numbered];

    pub fn slug(self) -> &'static str {
        match self {
            Self::DateTime => "date",
            Self::Numbered => "numbered",
            Self::Words => "words",
        }
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.slug() == s)
    }

    pub fn example(self) -> String {
        match self {
            Self::Numbered => "Recording 1".into(),
            _ => {
                let now = SystemTime::now();
                stamp(now, self == Self::Words)
            }
        }
    }
}

/// Local date and time as "2026-12-05 14.32" or "Dec 5 14.32". Dots, not
/// colons, since Windows file names can't hold a colon.
fn stamp(t: SystemTime, words: bool) -> String {
    let (y, mo, d, h, mi) = local_parts(t);
    if words {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {d} {h:02}.{mi:02}", MONTHS[(mo - 1) as usize])
    } else {
        format!("{y}-{mo:02}-{d:02} {h:02}.{mi:02}")
    }
}

/// Year, month, day, hour, minute in local time.
fn local_parts(t: SystemTime) -> (i64, u32, u32, u32, u32) {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + local_offset();
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, (rem / 3600) as u32, (rem / 60 % 60) as u32)
}

/// Days since 1970-01-01 to a date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The local time zone's offset from UTC in seconds, now.
#[cfg(windows)]
fn local_offset() -> i64 {
    #[repr(C)]
    struct SystemTimeW {
        year: u16,
        month: u16,
        dow: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    unsafe extern "system" {
        fn GetSystemTime(t: *mut SystemTimeW);
        fn GetLocalTime(t: *mut SystemTimeW);
    }
    let mut utc = SystemTimeW { year: 0, month: 0, dow: 0, day: 0, hour: 0, minute: 0, second: 0, ms: 0 };
    let mut local = SystemTimeW { year: 0, month: 0, dow: 0, day: 0, hour: 0, minute: 0, second: 0, ms: 0 };
    unsafe {
        GetSystemTime(&mut utc);
        GetLocalTime(&mut local);
    }
    let secs = |t: &SystemTimeW| {
        days_from_civil(t.year as i64, t.month as u32, t.day as u32) * 86_400
            + t.hour as i64 * 3600
            + t.minute as i64 * 60
    };
    secs(&local) - secs(&utc)
}

#[cfg(not(windows))]
fn local_offset() -> i64 {
    // `date +%z` gives "+0530"; ask once.
    use std::sync::OnceLock;
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        let out = std::process::Command::new("date").arg("+%z").output().ok();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let (sign, digits) = match text.as_bytes().first() {
            Some(b'-') => (-1, &text[1..]),
            Some(b'+') => (1, &text[1..]),
            _ => return 0,
        };
        let h: i64 = digits.get(0..2).and_then(|s| s.parse().ok()).unwrap_or(0);
        let m: i64 = digits.get(2..4).and_then(|s| s.parse().ok()).unwrap_or(0);
        sign * (h * 3600 + m * 60)
    })
}

#[cfg(windows)]
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// "Today 14.32", "Yesterday", "Dec 3", "2025-12-03": how the list shows when.
pub fn when(t: SystemTime, now: SystemTime) -> String {
    let (y, mo, d, h, mi) = local_parts(t);
    let (ny, nmo, nd, _, _) = local_parts(now);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    if (y, mo, d) == (ny, nmo, nd) {
        format!("{h:02}.{mi:02}")
    } else if y == ny {
        format!("{} {d}", MONTHS[(mo - 1) as usize])
    } else {
        format!("{y}-{mo:02}-{d:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_427), (2025, 12, 5));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn takes_get_free_names() {
        let dir = std::env::temp_dir().join("hush-tests").join("names");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = new_take_path(&dir, Naming::Numbered, SystemTime::now());
        assert_eq!(first.file_name().unwrap(), "Recording 1.wav");
        std::fs::write(&first, b"").unwrap();
        assert_eq!(new_take_path(&dir, Naming::Numbered, SystemTime::now()).file_name().unwrap(), "Recording 2.wav");
    }

    #[test]
    fn search_matches_name_and_words() {
        let e = Entry {
            path: "x.wav".into(),
            name: "Interview Sam".into(),
            modified: SystemTime::UNIX_EPOCH,
            bytes: 0,
            seconds: None,
            transcript: Some("we talked about the garden".into()),
        };
        assert!(e.matches("sam garden"));
        assert!(!e.matches("sam kitchen"));
    }

    #[test]
    fn rejects_bad_names() {
        assert!(rename(Path::new("a.wav"), "  ").is_err());
        assert!(rename(Path::new("a.wav"), "a/b").is_err());
    }
}
