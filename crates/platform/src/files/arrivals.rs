//! Tells when a file has come into one of the folders the user has chosen. What is new and complete is decided in `core/arrivals.rs`.
//! One thread for all of them, which sleeps until Windows says that something has changed, or a file on its way is due for a look.
use super::Watch;
use crate::{paths, tidying, Post};
use smooth_core::arrivals::{Arrivals, Listed};
use smooth_core::paths::join;
use smooth_core::tidying::Stand;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::Instant;
use windows::core::HSTRING;
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, INFINITE};

/// Folders at most. Windows waits for 64 things at a time.
pub const FOLDERS: usize = 20;
/// Milliseconds after a change until the folder is read, as there are many when something is copied.
const REST: u32 = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct Arrived {
    pub path: String,
    pub size: u64,
}

struct Folder {
    dir: String,
    change: HANDLE,
    files: Arrivals,
}
impl Drop for Folder {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.change);
        }
    }
}

/// For as long as what it gives is kept. `None` if there is nothing to watch. Nothing is sent or moved from here.
pub fn watch_all(folders: &[String], post: Post<Arrived>) -> Option<Watch> {
    if folders.is_empty() {
        return None;
    }
    let end = Arc::new(unsafe { OwnedHandle::from_raw_handle(CreateEventW(None, true, false, None).ok()?.0) });
    let (kept, folders) = (Watch(end.clone()), folders.to_vec());
    crate::util::thread("arrivals", move || {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let open = |f: &String| {
            let dir = paths::real(f).ok().flatten()?;
            // Asked for first, so that nothing is missed in between.
            let change = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_str()), false, what) }.ok()?;
            let files = Arrivals::new(&list(&dir)?);
            Some(Folder { dir, change, files })
        };
        let mut all: Vec<Folder> = folders.iter().take(FOLDERS).filter_map(open).collect();
        let start = Instant::now();
        let now = || start.elapsed().as_millis() as i64;
        while !all.is_empty() {
            let handles: Vec<HANDLE> = std::iter::once(HANDLE(end.as_raw_handle())).chain(all.iter().map(|f| f.change)).collect();
            let wait = all.iter().filter_map(|f| f.files.wait(now())).min().map_or(INFINITE, |w| w.clamp(50, 60_000) as u32);
            let r = unsafe { WaitForMultipleObjects(&handles, false, wait) };
            if r == WAIT_OBJECT_0 || r == WAIT_FAILED {
                break;
            }
            let called = (r != WAIT_TIMEOUT).then(|| (r.0 - WAIT_OBJECT_0.0) as usize - 1);
            if called.is_some() && unsafe { WaitForMultipleObjects(&handles[..1], false, REST) } != WAIT_TIMEOUT {
                break;
            }
            let mut gone = None;
            for (i, f) in all.iter_mut().enumerate() {
                if called == Some(i) {
                    if unsafe { FindNextChangeNotification(f.change) }.is_err() {
                        gone = Some(i);
                    }
                } else if f.files.wait(now()).is_none_or(|w| w > 50) {
                    continue;
                }
                let Some(there) = list(&f.dir) else { continue };
                for name in f.files.look(now(), &there, &|n| tidying::placed(&join(&f.dir, n))) {
                    let path = join(&f.dir, &name);
                    if tidying::in_use(&path) {
                        f.files.busy(now(), &name);
                    } else {
                        f.files.told(&name);
                        let size = there.iter().find(|t| t.0 == name).map_or(0, |t| t.1.size);
                        post(Arrived { path, size });
                    }
                }
            }
            if let Some(i) = gone {
                all.remove(i);
            }
        }
    });
    Some(kept)
}
/// The files in a folder; `None` if it cannot be read now.
fn list(dir: &str) -> Option<Vec<Listed>> {
    let one = |e: std::io::Result<std::fs::DirEntry>| {
        let e = e.ok()?;
        let m = e.metadata().ok().filter(|m| m.is_file() && !paths::hidden(m.file_attributes()))?;
        Some((e.file_name().to_string_lossy().into_owned(), Stand { size: m.len(), changed: m.last_write_time() }))
    };
    Some(std::fs::read_dir(dir).ok()?.filter_map(one).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    #[test]
    fn a_file_is_told_once_when_it_is_complete() {
        let dir = paths::scratch("arrivals");
        std::fs::write(join(&dir, "old.txt"), "x").unwrap();
        let (tx, rx) = channel();
        let tx = std::sync::Mutex::new(tx);
        let watch = watch_all(std::slice::from_ref(&dir), Arc::new(move |a| tx.lock().unwrap().send(a).unwrap_or_default()));
        std::thread::sleep(Duration::from_millis(500));
        let held = std::fs::File::create(join(&dir, "a.pdf")).unwrap();
        std::io::Write::write_all(&mut &held, b"12").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(4)).err(), Some(RecvTimeoutError::Timeout), "somebody still has it open");
        drop(held);
        let a = rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(a, Arrived { path: join(&dir, "a.pdf"), size: 2 });
        std::fs::rename(join(&dir, "a.pdf"), join(&dir, "b.pdf")).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(4)).err(), Some(RecvTimeoutError::Timeout), "only its name is new");
        drop(watch);
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).err(), Some(RecvTimeoutError::Disconnected));
        let _ = std::fs::remove_dir_all(dir);
    }
}
