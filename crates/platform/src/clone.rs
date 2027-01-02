//! What the open windows have open in them: once, when somebody asks for it. It only reads, and gives up early: nothing is brought to the
//! front, no memory of another program is opened, and what runs as administrator is left out with everything below it.
use crate::{runs, stats, util, wins};
use smooth_core::clone::{frame, from_file, opened, Bar, Frame, Process, Raw, Sort, Window};
use smooth_core::steps::stem;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, UNIX_EPOCH};
use windows::core::{s, w, Interface};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::{IShellWindows, IWebBrowser2, ShellWindows};

/// For all that other programs have to answer, and for the frame of one browser.
const ALL: Duration = Duration::from_secs(4);
const ONE: Duration = Duration::from_millis(1200);
/// An editor writes down its windows when it is no longer in front, which it has just become.
const WRITTEN: Duration = Duration::from_millis(300);
/// More than a frame, and more than somebody has running in terminals.
const PARTS: usize = 600;
const PROGRAMS: usize = 400;

/// Looks at these windows, which come with what is known of them already. Takes up to some seconds, so never on the thread of the interface.
pub fn look(windows: Vec<(isize, Window)>) -> Raw {
    let began = Instant::now();
    let strange = raised_ones();
    let mut windows: Vec<(isize, Window)> = windows.into_iter().filter(|w| !strange(w.1.pid)).collect();
    for (h, w) in &mut windows {
        w.console = wins::class(util::hwnd(*h)) == "ConsoleWindowClass";
    }
    // Other programs answer there, and one that hangs must not hold up the rest.
    let (tx, rx) = channel();
    let ask: Vec<(isize, Window)> = windows.iter().filter(|w| matches!(w.1.sort(), Sort::Browser | Sort::Explorer)).cloned().collect();
    if !ask.is_empty() {
        util::thread("clone-ask", move || {
            let mut folders = if ask.iter().any(|w| w.1.sort() == Sort::Explorer) { explorers() } else { HashMap::new() };
            for (h, w) in &ask {
                let said = match w.sort() {
                    Sort::Browser => (bar(*h, w), vec![]),
                    _ => (Bar::Unseen, folders.remove(h).unwrap_or_default()),
                };
                if tx.send((*h, said)).is_err() {
                    return;
                }
            }
        });
    } else {
        drop(tx);
    }
    let roots: Vec<u32> = windows.iter().filter(|w| matches!(w.1.sort(), Sort::Terminal | Sort::Editor)).map(|w| w.1.pid).collect();
    let (processes, ports) = if roots.is_empty() { Default::default() } else { (processes(&roots, &strange), runs::listeners()) };
    let programs: HashSet<String> = windows.iter().filter(|w| w.1.sort() == Sort::Editor).map(|w| stem(&w.1.exe)).collect();
    if !programs.is_empty() {
        std::thread::sleep(WRITTEN.saturating_sub(began.elapsed()));
    }
    let editors = programs.into_iter().flat_map(|p| lists(&p).into_iter().map(move |o| (p.clone(), o))).collect();
    while let Ok((h, (bar, folders))) = rx.recv_timeout(ALL.saturating_sub(began.elapsed())) {
        if let Some((_, w)) = windows.iter_mut().find(|w| w.0 == h) {
            (w.bar, w.folders) = (bar, folders);
        }
    }
    // For a browser that has not answered nobody knows whether it is private.
    for (_, w) in &mut windows {
        if w.sort() == Sort::Browser && w.bar == Bar::Unseen && frame(&w.exe, &w.aumid, &w.title, Frame::default()) == Bar::Private {
            w.bar = Bar::Private;
        }
    }
    Raw { windows: windows.into_iter().map(|w| w.1).collect(), processes, ports, editors }
}
/// Whether there is such a file or folder on a drive of this computer. One on the network could take long to answer.
pub fn there(path: &str) -> bool {
    matches!(path.as_bytes(), [d, b':', b'\\', ..] if stats::fixed().contains(&(d.to_ascii_uppercase() as char))) && Path::new(path).exists()
}

/// Says which programs have more rights than the desktop. Where Windows does not ask for them (UAC is off), all have the same.
fn raised_ones() -> impl Fn(u32) -> bool {
    let all_have = wins::elevated(std::process::id()) && !wins::raised();
    move |pid| !all_have && wins::elevated(pid)
}

/// These programs and everything they have started, as far as it still hangs together.
fn processes(roots: &[u32], strange: &dyn Fn(u32) -> bool) -> Vec<Process> {
    let parents = runs::parents();
    let mut below: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, parent) in &parents {
        below.entry(*parent).or_default().push(*pid);
    }
    let (mut out, mut seen) = (vec![], HashSet::new());
    let mut next: VecDeque<u32> = roots.iter().copied().collect();
    while let Some(pid) = next.pop_front().filter(|_| out.len() < PROGRAMS) {
        if pid == 0 || !seen.insert(pid) || strange(pid) {
            continue;
        }
        let Some(since) = util::started(pid) else { continue };
        let since = since.duration_since(UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as u64);
        out.push(Process { pid, parent: parents.get(&pid).copied().unwrap_or(0), since, exe: util::process_path(pid).unwrap_or_default(), line: line(pid).unwrap_or_default() });
        next.extend(below.get(&pid).into_iter().flatten());
    }
    out
}
/// The command line of a program. Windows gives it without opening the memory of the program, but has never promised to go on doing so:
/// where it does not, no commands are found, and that is all.
fn line(pid: u32) -> Option<String> {
    type Query = unsafe extern "system" fn(HANDLE, i32, *mut u8, u32, *mut u32) -> NTSTATUS;
    /// `ProcessCommandLineInformation`.
    const LINE: i32 = 60;
    unsafe {
        let query = GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|m| GetProcAddress(m, s!("NtQueryInformationProcess")))?;
        let query: Query = std::mem::transmute(query);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        // As long as a command line can be, with what stands in front of it. Of `u64` as there is a pointer in it.
        let mut room = vec![0u64; (size_of::<UNICODE_STRING>() + 65536 + 8) / 8];
        let (from, size, mut used) = (room.as_mut_ptr() as *mut u8, room.len() * 8, 0);
        let r = query(p, LINE, from, size as u32, &mut used);
        let _ = CloseHandle(p);
        if r.is_err() {
            return None;
        }
        let text = (from as *const UNICODE_STRING).read();
        let (at, len) = ((text.Buffer.0 as usize).checked_sub(from as usize)?, text.Length as usize);
        (at + len <= size && at % 2 == 0).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(from.add(at) as *const u16, len / 2)))
    }
}

/// The file in which VS Code, and what is made of it, keeps the windows it has open.
fn lists(program: &str) -> Vec<smooth_core::clone::Opened> {
    let folder = match program {
        "code" => "Code",
        "code - insiders" => "Code - Insiders",
        "cursor" => "Cursor",
        "windsurf" => "Windsurf",
        "vscodium" | "codium" => "VSCodium",
        _ => return vec![],
    };
    let Some(base) = std::env::var_os("APPDATA").map(PathBuf::from) else { return vec![] };
    util::read(base.join(folder).join(r"User\globalStorage\storage.json")).map(|t| opened(&t)).unwrap_or_default()
}

/// The folders in the windows of the Explorer, of each tab one.
fn explorers() -> HashMap<isize, Vec<String>> {
    let mut out: HashMap<isize, Vec<String>> = HashMap::new();
    unsafe {
        let Ok(all) = CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_LOCAL_SERVER) else { return out };
        for n in 0..all.Count().unwrap_or(0).min(100) {
            let Ok(one) = all.Item(&VARIANT::from(n)).and_then(|d| d.cast::<IWebBrowser2>()) else { continue };
            let (Ok(h), Ok(url)) = (one.HWND(), one.LocationURL()) else { continue };
            // What is no folder, such as the Recycle Bin, has no address.
            if let Some(path) = from_file(&url.to_string()) {
                let list = out.entry(h.0).or_default();
                if !list.contains(&path) {
                    list.push(path);
                }
            }
        }
    }
    out
}

/// What the frame of a browser says. Its pages are never looked into, and of a private window nothing is asked.
fn bar(h: isize, w: &Window) -> Bar {
    let say = |f: Frame| frame(&w.exe, &w.aumid, &w.title, f);
    if say(Frame::default()) == Bar::Private {
        return Bar::Private;
    }
    // One of which nobody knows how it marks a private window.
    if say(Frame { profile: Some("x".into()), ..Default::default() }) == Bar::Unsure {
        return Bar::Unsure;
    }
    if wins::hung(h) {
        return Bar::Unseen;
    }
    unsafe { read_frame(h, &say) }.unwrap_or_default()
}
unsafe fn read_frame(h: isize, say: &dyn Fn(Frame) -> Bar) -> windows::core::Result<Bar> {
    let until = Instant::now() + ONE;
    let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    ui.SetAutoSetFocus(false)?;
    ui.SetConnectionTimeout(500)?;
    ui.SetTransactionTimeout(700)?;
    let (every, want) = (ui.CreateTrueCondition()?, ui.CreateCacheRequest()?);
    for p in [UIA_ControlTypePropertyId, UIA_NamePropertyId, UIA_ClassNamePropertyId, UIA_AutomationIdPropertyId, UIA_SelectionItemIsSelectedPropertyId] {
        want.AddProperty(p)?;
    }
    let mut next = VecDeque::from([ui.ElementFromHandleBuildCache(util::hwnd(h), &want)?]);
    let (mut f, mut bar, mut edits, mut seen) = (Frame::default(), None, vec![], 0);
    while let Some(e) = next.pop_front().filter(|_| seen < PARTS && Instant::now() < until) {
        let Ok(all) = e.FindAllBuildCache(TreeScope_Children, &every, &want) else { continue };
        for n in 0..all.Length().unwrap_or(0) {
            let Ok(c) = all.GetElement(n) else { continue };
            seen += 1;
            let class = c.CachedClassName().unwrap_or_default().to_string();
            let kind = c.CachedControlType().unwrap_or_default();
            if kind == UIA_DocumentControlTypeId || class == "Chrome_RenderWidgetHostHWND" {
                continue;
            }
            if kind == UIA_TabItemControlTypeId {
                let front = c.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId).is_ok_and(|v| bool::try_from(&v).unwrap_or(false));
                f.tabs.push((c.CachedName().unwrap_or_default().to_string(), front));
                continue;
            }
            if class.contains("AvatarToolbarButton") {
                f.profile = c.CachedName().ok().map(|n| n.to_string());
            }
            if class == "OmniboxViewViews" || c.CachedAutomationId().is_ok_and(|i| i == "urlbar-input") {
                bar = Some(c);
            } else if kind == UIA_EditControlTypeId {
                edits.push(c);
            } else {
                next.push_back(c);
            }
        }
    }
    // Only now that it is known to be no private window the address is asked for.
    if matches!(say(f.clone()), Bar::Private | Bar::Unsure) {
        return Ok(say(f));
    }
    let value = |e: &IUIAutomationElement| e.GetCurrentPropertyValue(UIA_ValueValuePropertyId).ok().map(|v| v.to_string()).filter(|v| !v.is_empty());
    let found = match &bar {
        Some(b) => value(b).map(|v| (b, v)),
        None => edits.iter().find_map(|e| value(e).filter(|v| smooth_core::clone::clean(v).is_some()).map(|v| (e, v))),
    };
    if let Some((e, v)) = found {
        f.typing = e.CurrentHasKeyboardFocus().is_ok_and(|y| y.as_bool());
        f.address = Some(v);
    }
    Ok(say(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_command_line_can_be_read() {
        let l = line(std::process::id()).unwrap();
        let args: Vec<String> = std::env::args().collect();
        assert!(args.iter().all(|a| l.contains(a.as_str())), "{l}");
        assert_eq!(line(0), None);
    }
    #[test]
    fn what_was_started_is_found_below_us() {
        let mut c = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let all = processes(&[std::process::id()], &|_| false);
        let none = processes(&[std::process::id()], &|_| true);
        let _ = c.kill();
        let _ = c.wait();
        let p = all.iter().find(|p| p.pid == c.id()).unwrap();
        assert!(p.parent == std::process::id() && p.line.contains("127.0.0.1") && p.since >= all[0].since && stem(&p.exe) == "ping", "{p:?}");
        assert!(none.is_empty());
    }
    #[test]
    fn who_listens_has_a_number() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(runs::listeners().contains(&(l.local_addr().unwrap().port(), std::process::id())));
    }
    #[test]
    fn nothing_open_is_nothing_found() {
        let began = Instant::now();
        assert_eq!(look(vec![]), Raw::default());
        assert!(began.elapsed() < Duration::from_millis(200));
    }
    #[test]
    fn only_drives_of_this_computer_are_asked() {
        assert!(there(r"C:\Windows") && !there(r"C:\no such thing") && !there(r"\\nobody\c$") && !there("Windows"));
    }
}
