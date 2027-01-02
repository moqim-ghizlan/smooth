//! Files by what is known of them: first from the index of Windows, and where that does not look, by going through the folder. What is
//! looked for, and how it gets looser when nothing is found, is in `core/finding.rs`. This blocks.
use super::{ask, of_use};
use crate::{apps, paths};
use smooth_core::date::Date;
use smooth_core::finding::phrase::Phrase;
use smooth_core::finding::{Criteria, Known, Loosened, Place, Seen, Try};
use smooth_core::paths::{norm, Unfit};
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Storage::Search::IndexedState;
use windows::Storage::StorageFolder;
use windows::Win32::UI::Shell::*;

const TIME: Duration = Duration::from_secs(10);
const ENTRIES: usize = 200_000;
const DEEP: usize = 40;
/// So many that fit are kept of one way to look.
const KEPT: usize = 2_000;
/// So many are asked of the index at a time.
const PAGE: usize = 400;

/// Why there may be more than what was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Time,
    Count,
    Stopped,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The last changed first.
    pub files: Vec<Seen>,
    /// What had to be given up for these. Empty: they are what was asked for.
    pub loosened: Vec<Loosened>,
    /// There are more like these.
    pub more: bool,
    pub cut: Option<Cut>,
    /// No folder was named, and Windows has an index only of some.
    pub partly: bool,
}

/// What a phrase says, with 03/04 read the way this computer writes dates, and the folders that are there.
pub fn phrase(text: &str) -> Phrase {
    let today = Date::of(crate::util::local_now());
    let written = crate::util::short_date(Date::new(2001, 2, 3));
    let day_first = written.find('3') < written.find('2').filter(|_| !written.starts_with("2001"));
    smooth_core::finding::phrase::read(text, today, day_first, &|p| paths::real(p).is_ok_and(|p| p.is_some_and(|p| Path::new(&p).is_dir())))
}

/// `Err`: the folder cannot be looked at. `Ok(None)`: there is no such folder, or nothing to look for.
pub fn find(c: &Criteria, most: usize, stop: &AtomicBool) -> Result<Option<Found>, Unfit> {
    let given = match &c.folder {
        Some(Place::Path(p)) => Some(PathBuf::from(p)),
        Some(Place::Known(k)) => match known(*k) {
            Some(p) => Some(p),
            None => return Ok(None),
        },
        None => None,
    };
    let folder = match given {
        Some(p) => match paths::real(&p.to_string_lossy())?.filter(|p| Path::new(p).is_dir()) {
            Some(p) => Some(p),
            None => return Ok(None),
        },
        None => None,
    };
    if !c.any() && c.inside.is_none() {
        return Ok(None);
    }
    let tries = c.tries();
    let home = super::home().and_then(|h| norm(&h).ok());
    // An index that is off knows nothing of anybody's own folder either.
    let walked = match &folder {
        Some(f) => (indexed(f) != Some(IndexedState::FullyIndexed)).then(|| f.clone()),
        None => home.clone().filter(|h| indexed(h).is_none_or(|i| i == IndexedState::NotIndexed)),
    };
    let (mut by_hand, cut) = walked.map_or((vec![vec![]; tries.len()], None), |f| walk(&f, &tries, stop));
    let roots: Vec<String> = match &folder {
        Some(f) => vec![f.clone()],
        None => home.into_iter().chain(crate::stats::fixed().into_iter().map(|d| format!("{d}:\\"))).collect(),
    };
    let mut out = Found { cut, partly: folder.is_none(), ..Default::default() };
    for (t, own) in tries.iter().zip(&mut by_hand) {
        if stop.load(Relaxed) {
            out.cut = Some(Cut::Stopped);
        }
        let mut files = std::mem::take(own);
        let mut there: HashSet<String> = files.iter().map(|f| f.path.to_lowercase()).collect();
        if let Some(q) = t.question().filter(|_| out.cut != Some(Cut::Stopped)) {
            for r in &roots {
                let Ok(hits) = ask(r, &q, PAGE) else { continue };
                out.more |= hits.len() == PAGE;
                for h in hits.into_iter().filter(|h| wanted(r, &h.path)) {
                    let Some(s) = seen(&h.path).filter(|s| t.fits(s, true)) else { continue };
                    if there.insert(s.path.to_lowercase()) {
                        files.push(s);
                    }
                }
            }
        }
        if !files.is_empty() {
            files.sort_by_key(|f| std::cmp::Reverse(f.changed));
            out.more |= files.len() > most;
            files.truncate(most);
            return Ok(Some(Found { files, loosened: t.loosened.clone(), ..out }));
        }
        out.more = false;
    }
    Ok(Some(out))
}

fn known(k: Known) -> Option<PathBuf> {
    apps::known_dir(match k {
        Known::Downloads => &FOLDERID_Downloads,
        Known::Desktop => &FOLDERID_Desktop,
        Known::Documents => &FOLDERID_Documents,
        Known::Pictures => &FOLDERID_Pictures,
        Known::Videos => &FOLDERID_Videos,
        Known::Music => &FOLDERID_Music,
    })
}
fn indexed(dir: &str) -> Option<IndexedState> {
    StorageFolder::GetFolderFromPathAsync(&HSTRING::from(dir)).ok()?.join().ok()?.GetIndexedStateAsync().ok()?.join().ok()
}
/// Whoever names a folder of a program wants to see what is in it.
fn wanted(root: &str, path: &str) -> bool {
    path.get(root.trim_end_matches('\\').len()..).is_some_and(of_use)
}
/// From the disk, as the index can be late. Nothing is opened or fetched for it.
fn seen(path: &str) -> Option<Seen> {
    let path = norm(path).ok()?;
    let m = std::fs::symlink_metadata(&path).ok()?;
    Some(of(path, &m))
}
fn of(path: String, m: &std::fs::Metadata) -> Seen {
    Seen { path, folder: m.is_dir(), made: paths::local(m.creation_time()), changed: paths::local(m.last_write_time()), size: m.len() }
}

/// Goes through a folder once. Each file counts for the first way to look that it fits.
fn walk(root: &str, tries: &[Try], stop: &AtomicBool) -> (Vec<Vec<Seen>>, Option<Cut>) {
    let until = Instant::now() + TIME;
    let mut out = vec![vec![]; tries.len()];
    // Those further up come first, where people put things.
    let mut next = std::collections::VecDeque::from([(PathBuf::from(root), 0)]);
    let mut n = 0;
    while let Some((dir, deep)) = next.pop_front() {
        // One that may not be opened is passed over.
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            n += 1;
            if n > ENTRIES {
                return (out, Some(Cut::Count));
            }
            if n % 64 == 1 {
                if stop.load(Relaxed) {
                    return (out, Some(Cut::Stopped));
                }
                if Instant::now() > until {
                    return (out, Some(Cut::Time));
                }
            }
            let Ok(m) = e.metadata() else { continue };
            let Ok(path) = norm(&e.path().to_string_lossy()) else { continue };
            // A link may lead back up, and never end.
            if m.is_symlink() || paths::hidden(m.file_attributes()) || !wanted(root, &path) {
                continue;
            }
            if m.is_dir() && deep < DEEP && wanted(root, &format!("{path}\\")) {
                next.push_back((e.path(), deep + 1));
            }
            let s = of(path, &m);
            if let Some(i) = tries.iter().position(|t| t.fits(&s, false)).filter(|i| out[*i].len() < KEPT) {
                out[i].push(s);
            }
        }
    }
    (out, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::paths::join;

    #[test]
    fn goes_through_a_folder_and_not_round_in_circles() {
        let dir = paths::scratch("find");
        let sub = join(&dir, "sub");
        std::fs::create_dir_all(join(&dir, "node_modules")).unwrap();
        std::fs::create_dir(&sub).unwrap();
        for f in [r"sub\Facture EDF.pdf", r"node_modules\facture.pdf", "other.txt"] {
            std::fs::write(join(&dir, f), "x").unwrap();
        }
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J", &join(&sub, "up"), &dir]).status().unwrap().success());
        let words = |w: &[&str]| w.iter().map(|w| vec![w.to_string()]).collect();
        let c = Criteria { words: words(&["facture"]), folder: Some(Place::Path(dir.clone())), ..Default::default() };
        let stop = AtomicBool::new(false);
        let f = find(&c, 10, &stop).unwrap().unwrap();
        assert_eq!(f.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [join(&sub, "Facture EDF.pdf")]);
        assert!(f.loosened.is_empty() && f.cut.is_none() && !f.more);
        // Nothing has both words, so one has to do, and it says so.
        let f = find(&Criteria { words: words(&["facture", "water"]), ..c.clone() }, 10, &stop).unwrap().unwrap();
        assert!(f.files.len() == 1 && f.loosened.contains(&Loosened::SomeWords));
        stop.store(true, Relaxed);
        assert_eq!(find(&c, 10, &stop).unwrap().unwrap().cut, Some(Cut::Stopped));
        assert_eq!(find(&Criteria { folder: Some(Place::Path(r"Q:\none".into())), ..c }, 10, &stop), Ok(None));
        let _ = std::fs::remove_dir(join(&sub, "up"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
