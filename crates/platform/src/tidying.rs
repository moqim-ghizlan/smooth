//! Moves files the way the user has accepted, and back. Nothing is ever replaced, and what goes to another disk is only deleted here once
//! the copy there has been compared with it. What may go where is decided in `core/tidying.rs`. All of this blocks.
use crate::paths::{self, stand};
use smooth_core::date::Date;
use smooth_core::paths::{join, name, parent, same, Unfit};
use smooth_core::tidying::*;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::{Error, HRESULT, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;

/// The name of the second content in which Windows keeps where a file is from.
const MARK: &str = ":Zone.Identifier";

/// What lies in a folder itself, and when each was changed: what is not hidden, not a link and not on its way. `bool`: there is more.
pub fn items(folder: &str, rules: &Rules, most: usize) -> Result<(Vec<(Item, Date)>, bool), Unfit> {
    let Some(folder) = paths::real(folder)? else { return Ok((vec![], false)) };
    rules.allow(&folder)?;
    let (mut out, mut more) = (vec![], false);
    for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if !m.is_file() || paths::hidden(m.file_attributes()) || name.starts_with(['.', '~']) || smooth_core::downloads::unfinished(&name) {
            continue;
        }
        if out.len() == most {
            more = true;
            break;
        }
        let stand = Stand { size: m.len(), changed: m.last_write_time() };
        out.push((Item { path: join(&folder, &name), stand }, Date::of(paths::local(stand.changed))));
    }
    out.sort_by_cached_key(|i| i.0.path.to_lowercase());
    Ok((out, more))
}
/// The folders files may go to: those the user has given, and what is in them, down to three deep.
pub fn folders(rules: &Rules, most: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut next: VecDeque<(String, usize)> = rules.roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut looked = 0;
    while let Some((dir, deep)) = next.pop_front().filter(|_| out.len() < most) {
        if out.iter().any(|o| same(o, &dir)) {
            continue;
        }
        if deep < 3 {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                looked += 1;
                if looked > 20_000 {
                    break;
                }
                let Ok(m) = e.metadata() else { continue };
                let p = join(&dir, &e.file_name().to_string_lossy());
                if m.is_dir() && !m.is_symlink() && !paths::hidden(m.file_attributes()) && rules.allow(&p).is_ok() {
                    next.push_back((p, deep + 1));
                }
            }
        }
        out.push(dir);
    }
    out
}
/// For `plan`: whether there is something with this path.
pub fn taken(path: &str) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// What was put somewhere by us, so that a watched folder does not call it new.
static PLACED: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
pub(crate) fn placed(path: &str) -> bool {
    PLACED.lock().unwrap().iter().any(|p| same(p, path))
}
fn place(path: &str) {
    let mut all = PLACED.lock().unwrap();
    all.push_back(path.into());
    if all.len() > 500 {
        all.pop_front();
    }
}
/// Whether somebody writes it, as nobody can be kept from that then.
pub(crate) fn in_use(path: &str) -> bool {
    hold(path).is_err()
}
/// Nobody can write it while this is kept.
fn hold(path: &str) -> std::result::Result<File, Left> {
    let f = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path);
    f.map_err(|e| why(e.raw_os_error().unwrap_or(0) as u32))
}
fn why(code: u32) -> Left {
    match WIN32_ERROR(code) {
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_USER_MAPPED_FILE => Left::Busy,
        ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => Left::Taken,
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Left::Gone,
        ERROR_DISK_FULL | ERROR_HANDLE_DISK_FULL => Left::Full,
        _ => Left::Failed,
    }
}
fn is(e: &Error, code: WIN32_ERROR) -> bool {
    e.code() == HRESULT::from_win32(code.0)
}

/// Does what is on in a plan. `note` keeps the batch on the disk and is called before and after every file; where it cannot, nothing is moved.
/// The journal is what makes undoing possible.
pub fn carry_out(plan: &[Move], rules: &Rules, batch: &mut Batch, stop: &AtomicBool, note: &mut dyn FnMut(&Batch) -> bool) {
    for m in plan.iter().filter(|m| m.on) {
        if stop.load(Relaxed) {
            break;
        }
        let at = batch.entries.len();
        batch.entries.push(Entry { from: m.from.clone(), to: m.to.clone(), stand: m.stand, made: None, state: State::Going });
        let mut tell = |to: &str, made: Option<&str>| {
            batch.entries[at].to = to.into();
            batch.entries[at].made = made.map(String::from);
            note(batch)
        };
        let r = one(m, rules, &mut tell);
        batch.entries[at].state = match r {
            Ok((to, now)) => {
                place(&to);
                (batch.entries[at].to, batch.entries[at].stand) = (to, now);
                State::Done
            }
            Err(l) => State::Left(l),
        };
        note(batch);
    }
}
fn one(m: &Move, rules: &Rules, tell: &mut dyn FnMut(&str, Option<&str>) -> bool) -> std::result::Result<(String, Stand), Left> {
    m.sound(rules)?;
    let from = &m.from;
    match stand(from) {
        None => return Err(Left::Gone),
        Some(s) if s != m.stand => return Err(Left::Changed),
        _ => {}
    }
    let inside = |folder: &str| {
        let real = paths::real(folder).map_err(Left::Unfit)?.ok_or(Left::Gone)?;
        rules.allow(&real).map_err(Left::Unfit)?;
        Ok(real)
    };
    inside(&parent(from))?;
    let mut made = None;
    if let Some(new) = m.new.as_deref().filter(|n| !Path::new(n).is_dir()) {
        inside(&parent(new))?;
        std::fs::create_dir(new).map_err(|_| Left::Folder)?;
        made = Some(new);
    }
    // Links are followed only now: a folder may have become one since the plan was made.
    let folder = inside(&parent(&m.to))?;
    let mut last = Left::Taken;
    for to in numbered(&folder, name(&m.to)).take(50) {
        if same(&to, from) && &to != from || !taken(&to) {
            if !tell(&to, made) {
                last = Left::Failed;
                break;
            }
            match shift(from, &to, m.stand) {
                Ok(now) => return Ok((to, now)),
                // Somebody was faster.
                Err(Left::Taken) => {}
                Err(l) => {
                    last = l;
                    break;
                }
            }
        }
    }
    // One that was made for nothing. With something in it, Windows keeps it.
    if let Some(f) = made {
        let _ = std::fs::remove_dir(f);
    }
    Err(last)
}

/// One file to exactly this name, or not at all.
fn shift(from: &str, to: &str, was: Stand) -> std::result::Result<Stand, Left> {
    let held = hold(from)?;
    if stand(from) != Some(was) {
        return Err(Left::Changed);
    }
    // Without the flag that replaces what is there.
    match unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVEFILE_WRITE_THROUGH) } {
        Ok(()) => stand(to).ok_or(Left::Gone),
        Err(e) if is(&e, ERROR_NOT_SAME_DEVICE) => across(held, from, to),
        Err(e) => Err(why(e.code().0 as u32 & 0xffff)),
    }
}
/// A copy that is gone again unless it was kept.
struct Copy(String, bool);
impl Drop for Copy {
    fn drop(&mut self) {
        if !self.1 {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}
/// To another disk. Until the copy is there, has its name and is the same, the file stays where it is.
fn across(mut held: File, from: &str, to: &str) -> std::result::Result<Stand, Left> {
    let code = |e: std::io::Error| why(e.raw_os_error().unwrap_or(0) as u32);
    if held.metadata().map_err(code)?.permissions().readonly() {
        return Err(Left::ReadOnly);
    }
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let on_way = join(&parent(to), &format!(".smooth-{}-{}.part", std::process::id(), NEXT.fetch_add(1, Relaxed)));
    if taken(&on_way) {
        return Err(Left::Taken);
    }
    let mut copy = Copy(on_way.clone(), false);
    unsafe { CopyFileExW(&HSTRING::from(from), &HSTRING::from(&on_way), None, None, None, COPY_FILE_FAIL_IF_EXISTS) }.map_err(|e| why(e.code().0 as u32 & 0xffff))?;
    // A stick cannot keep the mark of what is from the internet, and Windows would no longer warn of it.
    let mark = std::fs::read(format!("{from}{MARK}")).ok();
    if mark.is_some() && std::fs::read(format!("{on_way}{MARK}")).ok() != mark {
        return Err(Left::Mark);
    }
    let mut there = OpenOptions::new().read(true).write(true).open(&on_way).map_err(code)?;
    there.sync_all().map_err(code)?;
    if !alike(&mut held, &mut there).map_err(code)? {
        return Err(Left::Failed);
    }
    drop(there);
    unsafe { MoveFileExW(&HSTRING::from(&on_way), &HSTRING::from(to), MOVEFILE_WRITE_THROUGH) }.map_err(|e| why(e.code().0 as u32 & 0xffff))?;
    copy.0 = to.into();
    delete(&held, from)?;
    copy.1 = true;
    stand(to).ok_or(Left::Gone)
}
fn alike(a: &mut File, b: &mut File) -> std::io::Result<bool> {
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}
/// Deletes a file, if the one with this path is still the one that is held.
fn delete(held: &File, path: &str) -> std::result::Result<(), Left> {
    let share = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;
    let f = OpenOptions::new().access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0).share_mode(share).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path).map_err(|_| Left::Busy)?;
    let number = |f: &File| {
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i) }.ok().map(|()| (i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow))
    };
    if number(held).is_none() || number(held) != number(&f) {
        return Err(Left::Changed);
    }
    let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe { SetFileInformationByHandle(HANDLE(f.as_raw_handle()), FileDispositionInfo, &gone as *const _ as _, size_of_val(&gone) as u32) }.map_err(|_| Left::Failed)
}

/// Brings back what a batch has moved, the last one first. A file that has changed since, or whose old place is taken, stays. `note` as in `carry_out`.
pub fn undo(batch: &mut Batch, rules: &Rules, note: &mut dyn FnMut(&Batch) -> bool) {
    for i in (0..batch.entries.len()).rev() {
        let e = batch.entries[i].clone();
        if e.state != State::Done {
            continue;
        }
        batch.entries[i].state = State::Going;
        batch.entries[i].state = if !note(batch) {
            State::Done
        } else {
            match back(&e, rules) {
                Ok(()) => State::Undone,
                Err(l) => State::Kept(l),
            }
        };
        note(batch);
    }
    // What was made for these files, where nothing is in it: Windows refuses otherwise.
    for f in batch.entries.iter().rev().filter(|e| e.state == State::Undone).filter_map(|e| e.made.as_ref()) {
        if rules.open(f).is_ok() {
            let _ = std::fs::remove_dir(f);
        }
    }
}
fn back(e: &Entry, rules: &Rules) -> std::result::Result<(), Left> {
    match stand(&e.to) {
        None => return Err(Left::Gone),
        Some(s) if s != e.stand => return Err(Left::Changed),
        _ => {}
    }
    for p in [&e.from, &e.to] {
        rules.open(&parent(p)).map_err(Left::Unfit)?;
        let real = paths::real(&parent(p)).map_err(Left::Unfit)?.ok_or(Left::Folder)?;
        rules.open(&real).map_err(Left::Unfit)?;
    }
    if taken(&e.from) && !same(&e.from, &e.to) {
        return Err(Left::Taken);
    }
    shift(&e.to, &e.from, e.stand)?;
    place(&e.from);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &str, file: &str, text: &str) -> String {
        let p = join(dir, file);
        std::fs::create_dir_all(parent(&p)).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
    fn going(from: &str, to: &str) -> Move {
        Move { from: from.into(), to: to.into(), stand: stand(from).unwrap(), new: None, on: true }
    }
    fn run(plan: &[Move], rules: &Rules) -> Batch {
        let (mut b, mut notes) = (Batch::default(), 0);
        carry_out(plan, rules, &mut b, &AtomicBool::new(false), &mut |_| {
            notes += 1;
            true
        });
        assert!(notes >= b.entries.iter().filter(|e| e.state == State::Done).count() * 2);
        b
    }
    fn text(p: &str) -> String {
        std::fs::read_to_string(p).unwrap_or_default()
    }

    #[test]
    fn moves_without_replacing_and_brings_back() {
        let dir = paths::scratch("tidy");
        let rules = paths::rules(std::slice::from_ref(&dir));
        let (a, b) = (write(&dir, r"in\a.txt", "a"), write(&dir, r"in\b.txt", "b"));
        write(&dir, r"docs\x.txt", "was here");
        std::fs::write(format!("{a}{MARK}"), "[ZoneTransfer]\r\nZoneId=3").unwrap();
        let (x, new) = (join(&dir, r"docs\x.txt"), join(&dir, r"docs\new"));
        let plan = [going(&a, &x), Move { new: Some(new.clone()), ..going(&b, &join(&new, "b.txt")) }];
        let mut done = run(&plan, &rules);
        assert!(done.entries.iter().all(|e| e.state == State::Done), "{done:?}");
        let second = join(&dir, r"docs\x (2).txt");
        assert_eq!((text(&x), text(&second), done.entries[0].to.clone()), ("was here".into(), "a".into(), second.clone()));
        assert!(text(&format!("{second}{MARK}")).contains("ZoneId=3") && placed(&second));
        // One of them was written in the meantime, and stays.
        std::fs::write(&second, "changed").unwrap();
        undo(&mut done, &rules, &mut |_| true);
        assert_eq!(done.entries.iter().map(|e| e.state).collect::<Vec<_>>(), [State::Kept(Left::Changed), State::Undone]);
        assert!(text(&b) == "b" && !Path::new(&new).exists() && text(&second) == "changed");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn what_is_written_or_taken_or_leads_away_stays() {
        let dir = paths::scratch("tidy-stays");
        let rules = paths::rules(std::slice::from_ref(&dir));
        let a = write(&dir, "a.txt", "a");
        std::fs::create_dir(join(&dir, "docs")).unwrap();
        let m = going(&a, &join(&dir, r"docs\a.txt"));
        let open = OpenOptions::new().append(true).open(&a).unwrap();
        assert_eq!(run(std::slice::from_ref(&m), &rules).entries[0].state, State::Left(Left::Busy));
        drop(open);
        // The folder has become a link to where things start.
        std::fs::remove_dir(join(&dir, "docs")).unwrap();
        let windows = std::env::var("SystemRoot").unwrap();
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J", &join(&dir, "docs"), &windows]).status().unwrap().success());
        assert!(matches!(run(std::slice::from_ref(&m), &rules).entries[0].state, State::Left(Left::Unfit(_))));
        let _ = std::fs::remove_dir(join(&dir, "docs"));
        std::fs::write(&a, "longer").unwrap();
        assert_eq!(run(&[m], &rules).entries[0].state, State::Left(Left::Changed));
        // Where nothing can be written down, nothing is moved.
        let mut b = Batch::default();
        carry_out(&[going(&a, &join(&dir, "b.txt"))], &rules, &mut b, &AtomicBool::new(false), &mut |_| false);
        assert!(b.entries[0].state == State::Left(Left::Failed) && text(&a) == "longer");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn the_way_to_another_disk_loses_nothing() {
        // The same disk does as well: only the way is another.
        let dir = paths::scratch("tidy-across");
        let (a, b) = (write(&dir, "a.txt", "text"), join(&dir, "b.txt"));
        std::fs::write(format!("{a}{MARK}"), "ZoneId=3").unwrap();
        write(&dir, "c.txt", "was here");
        assert_eq!(across(hold(&a).unwrap(), &a, &join(&dir, "c.txt")), Err(Left::Taken));
        assert_eq!((text(&a), text(&join(&dir, "c.txt"))), ("text".into(), "was here".into()));
        let now = across(hold(&a).unwrap(), &a, &b).unwrap();
        assert!(now.size == 4 && !Path::new(&a).exists() && text(&b) == "text" && text(&format!("{b}{MARK}")) == "ZoneId=3");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing is left on the way");
        let _ = std::fs::remove_dir_all(dir);
    }
}
