//! The programs a workspace starts: each with everything it starts itself in a job, so that they can be told from all others and
//! ended together. They are not ours to end otherwise: the job has no such rule, and whatever runs goes on without us.
use crate::{util, wins};
use smooth_core::runs::{written, News, Program};
use smooth_core::steps::{quoted, shares_process, Shell};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_void, OsString};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SW_SHOWNOACTIVATE};

/// A server that is still there after this has started.
const SETTLED: Duration = Duration::from_secs(1);
/// How long a program has to end after Ctrl+C, and then after the stronger Ctrl+Break, which some take for the first time.
const PATIENCE: [(&str, Duration); 2] = [("c", Duration::from_millis(3000)), ("break", Duration::from_millis(2500))];
/// How long Ctrl+C may take to come back to whoever has pressed it.
const HEARS: Duration = Duration::from_millis(300);
/// So much of the end of what was written is read.
const TAIL: u64 = 64 << 10;
/// More than a job has in it.
const MOST: usize = 4096;
/// Everything that can be done with a job.
const ALL: u32 = 0x1F003F;

struct Owned(HANDLE);
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
    unsafe { OpenProcess(rights, false, pid).ok().map(Owned) }
}
/// When a process was started, as Windows counts. `None` if it has ended.
fn since(p: &Owned) -> Option<u64> {
    let (mut from, mut to, mut kernel, mut user) = Default::default();
    let here = unsafe { WaitForSingleObject(p.0, 0) } == WAIT_TIMEOUT;
    unsafe { GetProcessTimes(p.0, &mut from, &mut to, &mut kernel, &mut user) }.ok()?;
    here.then_some((from.dwHighDateTime as u64) << 32 | from.dwLowDateTime as u64)
}
const LOOK: PROCESS_ACCESS_RIGHTS = PROCESS_ACCESS_RIGHTS(PROCESS_QUERY_LIMITED_INFORMATION.0 | PROCESS_SYNCHRONIZE.0);

/// The program with this number right now.
pub fn program(pid: u32) -> Option<Program> {
    since(&open(pid, LOOK)?).map(|since| Program { pid, since })
}
pub fn there(p: Program) -> bool {
    program(p.pid) == Some(p)
}

/// What to start, and how.
pub struct Order<'a> {
    pub line: &'a str,
    pub shell: Shell,
    /// Empty for the folder of the user.
    pub folder: &'a str,
    /// In a window of its own, with nothing written to the file.
    pub shown: bool,
    /// It was proposed by an AI: the window stays after it, to be read, and without one it asks nobody anything.
    pub alone: bool,
    /// Where it writes. What is in there from before goes.
    pub out: &'a Path,
}
impl Order<'_> {
    fn command(&self) -> String {
        let always = |t: &str| if t.contains([' ', '"', '\t', '\n']) { quoted(t) } else { format!("\"{t}\"") };
        match self.shell {
            // Without the profile, which is for a person at a keyboard. Scripts from this computer may run, or there would be no `npm`.
            Shell::PowerShell => {
                let how = match (self.alone, self.shown) {
                    (false, _) => "",
                    (true, false) => " -NonInteractive",
                    (true, true) => " -NoExit",
                };
                format!("\"{}\" -NoLogo -NoProfile{how} -ExecutionPolicy RemoteSigned -Command {}", util::system(r"WindowsPowerShell\v1.0\powershell.exe"), always(self.line))
            }
            // It takes off the outer quotes and nothing else.
            Shell::Cmd => format!("\"{}\" /d /s {} \"{}\"", util::system("cmd.exe"), if self.alone && self.shown { "/k" } else { "/c" }, self.line),
            Shell::None => self.line.trim().into(),
        }
    }
}

/// Our variables without those that are only about us.
fn environment() -> Vec<u16> {
    let mut all: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(k, _)| !k.to_string_lossy().to_uppercase().starts_with("SMOOTH_")).collect();
    all.sort_by_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut out: Vec<u16> = all.iter().flat_map(|(k, v)| k.encode_wide().chain([b'=' as u16]).chain(v.encode_wide()).chain([0])).collect();
    out.push(0);
    out
}
/// The name of its job, which Windows knows for as long as somebody holds on to it. The programs in it do so themselves, see `hand_on`, so
/// whoever comes after us finds all that belongs to it.
fn job_name(p: Program) -> HSTRING {
    format!("Local\\Smooth run {} {}", p.pid, p.since).into()
}

/// A program that was started, with all that came from it.
pub struct Run {
    pub program: Program,
    /// `None` if it had ended before we came, and only what it has started is left.
    first: Option<Owned>,
    job: Owned,
}
impl Run {
    /// Start it. The reason in the words of Windows if it does not.
    pub fn start(o: &Order) -> Result<Run, String> {
        // What we start gets our rights, and this is not for those of an administrator.
        if wins::raised() {
            return Err(windows::core::Error::from(ERROR_ACCESS_DENIED).message());
        }
        unsafe { Self::create(o) }.map_err(|e| e.message())
    }
    unsafe fn create(o: &Order) -> windows::core::Result<Run> {
        unsafe {
            // It stays on across programs to ignore Ctrl+C, and the one that watches over us starts us that way.
            let _ = SetConsoleCtrlHandler(None, false);
            let mut files = vec![];
            if !o.shown {
                let _ = std::fs::create_dir_all(o.out.parent().unwrap_or(o.out));
                let _ = std::fs::remove_file(o.out);
                files.push(File::open("NUL")?);
                files.push(OpenOptions::new().append(true).create(true).open(o.out)?);
            }
            let handles: Vec<HANDLE> = files.iter().map(|f| HANDLE(f.as_raw_handle())).collect();
            for h in &handles {
                SetHandleInformation(*h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
            }
            let mut room = 0;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut room);
            let mut list = vec![0usize; room.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr() as _);
            InitializeProcThreadAttributeList(Some(list), 1, None, &mut room)?;
            let mut s = STARTUPINFOEXW::default();
            s.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            let mut flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;
            if let [nothing, out] = handles[..] {
                // These two and nothing else of ours.
                UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, Some(handles.as_ptr() as *const c_void), size_of_val(&handles[..]), None, None)?;
                s.lpAttributeList = list;
                s.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
                (s.StartupInfo.hStdInput, s.StartupInfo.hStdOutput, s.StartupInfo.hStdError) = (nothing, out, out);
                flags |= CREATE_NO_WINDOW;
            } else {
                s.StartupInfo.dwFlags = STARTF_USESHOWWINDOW;
                s.StartupInfo.wShowWindow = SW_SHOWNOACTIVATE.0 as u16;
                flags |= CREATE_NEW_CONSOLE;
            }
            let folder = if o.folder.is_empty() { std::env::var("USERPROFILE").unwrap_or_default() } else { o.folder.into() };
            let (folder, env) = (HSTRING::from(folder), environment());
            let mut i = PROCESS_INFORMATION::default();
            let mut go = |flags| {
                // Windows writes into it.
                let mut line: Vec<u16> = o.command().encode_utf16().chain([0]).collect();
                CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, !handles.is_empty(), flags, Some(env.as_ptr() as *const c_void), &folder, &s.StartupInfo, &mut i)
            };
            // Whoever started us may end all that came from us, unless it lets go of them.
            let made = go(flags | CREATE_BREAKAWAY_FROM_JOB).or_else(|e| if e.code() == ERROR_ACCESS_DENIED.to_hresult() { go(flags) } else { Err(e) });
            DeleteProcThreadAttributeList(list);
            made?;
            let (first, thread) = (Owned(i.hProcess), Owned(i.hThread));
            let held = || -> windows::core::Result<(Program, Owned)> {
                let program = Program { pid: i.dwProcessId, since: since(&first).ok_or(windows::core::Error::from(ERROR_PROCESS_ABORTED))? };
                let job = Owned(CreateJobObjectW(None, &job_name(program))?);
                AssignProcessToJobObject(job.0, first.0)?;
                // Without it only a restart of ours would not find it again.
                give(&job, &first);
                if ResumeThread(thread.0) == u32::MAX {
                    return Err(windows::core::Error::from_thread());
                }
                Ok((program, job))
            };
            match held() {
                Ok((program, job)) => Ok(Run { program, first: Some(first), job }),
                // Nothing runs that could not be ended.
                Err(e) => {
                    let _ = TerminateProcess(first.0, 1);
                    Err(e)
                }
            }
        }
    }
    /// One that an earlier copy of us has started.
    pub fn again(p: Program) -> Option<Run> {
        unsafe {
            let job = Owned(OpenJobObjectW(ALL, false, &job_name(p)).ok()?);
            // The name says whose job it was, also when the number of that program belongs to another one by now.
            let first = open(p.pid, LOOK).filter(|f| since(f) == Some(p.since) && inside(&job, f));
            let run = Run { program: p, first, job };
            run.alive().then_some(run)
        }
    }

    /// All that is running of it, without a browser or an editor it has opened for somebody: those have other things in them by now.
    fn pids(&self) -> Vec<u32> {
        let mut room = vec![0usize; MOST + 1];
        // With more than that an error comes, and as many as there is room for.
        let _ = unsafe { QueryInformationJobObject(Some(self.job.0), JobObjectBasicProcessIdList, room.as_mut_ptr() as _, size_of_val(&room[..]) as u32, None) };
        let n = unsafe { (*(room.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST)).NumberOfProcessIdsInList } as usize;
        // Two numbers of half the size are in front of them.
        let mut all: Vec<u32> = room[1..].iter().take(n).map(|p| *p as u32).filter(|p| *p != 0).collect();
        let shared: Vec<u32> = all.iter().copied().filter(|p| is_shared(*p)).collect();
        if shared.is_empty() {
            return all;
        }
        // At the end, as they are the last to wait for.
        all.sort_by_key(|p| shared.contains(p));
        // One without a window that can be seen is at work for the program, as in tests. A minimised one counts as seen.
        let seen: HashSet<u32> = wins::all().into_iter().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool()).map(wins::pid).filter(|p| shared.contains(p)).collect();
        if seen.is_empty() {
            return all;
        }
        let parents = parents();
        all.into_iter().filter(|p| !comes_from(*p, &seen, &parents)).collect()
    }
    pub fn alive(&self) -> bool {
        !self.pids().is_empty()
    }
    /// Waits until nothing of it is left, for so long or for good. `true` if so.
    fn rest(&self, time: Option<Duration>) -> bool {
        let until = time.map(|t| Instant::now() + t);
        let mut given = HashSet::new();
        loop {
            let pids = self.pids();
            if pids.is_empty() {
                return true;
            }
            let left = until.map(|u| u.saturating_duration_since(Instant::now()));
            if left.is_some_and(|l| l.is_zero()) {
                return false;
            }
            if until.is_none() {
                self.hand_on(&pids, &mut given);
            }
            // Once a browser has its window, it is no longer waited for. Until then it is worth another look.
            let most = if is_shared(pids[0]) { 5000 } else { INFINITE };
            let ms = left.map_or(most, |l| (l.as_millis() as u32).min(most));
            // Each of them has to end, so any will do. One that cannot be waited for has just ended, most likely.
            if let Some(p) = pids.iter().find_map(|p| open(*p, LOOK).filter(|h| inside(&self.job, h))) {
                unsafe { WaitForSingleObject(p.0, ms) };
            } else {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    /// Tells what becomes of it, and comes back when nothing of it is left. Nothing is asked again and again for that.
    pub fn watch(&self, lasts: bool, hear: impl Fn(News)) {
        let Some(first) = &self.first else {
            self.rest(None);
            return hear(News::Gone);
        };
        let wait = |ms| unsafe { WaitForSingleObject(first.0, ms) } != WAIT_TIMEOUT;
        let early = wait(SETTLED.as_millis() as u32);
        // It may end while nobody of ours is there to see it.
        self.hand_on(&self.pids(), &mut HashSet::new());
        if early {
            hear(News::Ended(code(first)));
        }
        // Some only start the server and go.
        if lasts && (!early || self.alive()) {
            hear(News::Ready);
        }
        if !early {
            wait(INFINITE);
            hear(News::Ended(code(first)));
        }
        self.rest(None);
        hear(News::Gone);
    }
    /// Whoever of them lives longest keeps the job, and its name with it.
    fn hand_on(&self, pids: &[u32], given: &mut HashSet<Program>) {
        for p in pids.iter().filter_map(|p| open(*p, LOOK | PROCESS_DUP_HANDLE).map(|h| (*p, h))) {
            let Some(since) = since(&p.1).filter(|_| inside(&self.job, &p.1)) else { continue };
            if given.insert(Program { pid: p.0, since }) {
                give(&self.job, &p.1);
            }
        }
    }
    /// Ask it to end, as with Ctrl+C in its window. Takes seconds. `false` if something of it is still there.
    pub fn interrupt(&self) -> bool {
        for (how, time) in PATIENCE {
            // While we hold on to them, their numbers are not given to others.
            let held: Vec<(u32, Owned)> = self.pids().into_iter().filter_map(|p| open(p, LOOK).filter(|h| inside(&self.job, h)).map(|h| (p, h))).collect();
            if let (false, Ok(exe)) = (held.is_empty(), std::env::current_exe()) {
                // A program is part of one window for text at a time, and would take the Ctrl+C itself. So another one of us does it.
                let pids = held.iter().take(200).map(|(p, _)| p.to_string());
                let helper = Command::new(exe).arg("--interrupt").arg(how).args(pids).creation_flags(CREATE_NO_WINDOW.0).spawn();
                if let Ok(mut h) = helper {
                    unsafe {
                        let p = HANDLE(h.as_raw_handle());
                        if WaitForSingleObject(p, 3000) == WAIT_TIMEOUT {
                            let _ = h.kill();
                        }
                    }
                    let _ = h.wait();
                }
            }
            if self.rest(Some(time)) {
                return true;
            }
        }
        false
    }
    /// End all of it at once. What it had in mind to write is lost.
    pub fn force(&self) {
        // Some start another one the moment one ends.
        for _ in 0..5 {
            let mut room = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let _ = unsafe { QueryInformationJobObject(Some(self.job.0), JobObjectBasicAccountingInformation, &mut room as *mut _ as _, size_of_val(&room) as u32, None) };
            let pids = self.pids();
            if pids.is_empty() {
                return;
            }
            if pids.len() == room.ActiveProcesses as usize {
                let _ = unsafe { TerminateJobObject(self.job.0, 1) };
            } else {
                // The browser or the editor stays.
                for p in pids.into_iter().filter_map(|p| open(p, LOOK | PROCESS_TERMINATE)).filter(|p| inside(&self.job, p)) {
                    let _ = unsafe { TerminateProcess(p.0, 1) };
                }
            }
            if self.rest(Some(Duration::from_millis(500))) {
                return;
            }
        }
    }
}
fn is_shared(pid: u32) -> bool {
    util::process_path(pid).is_some_and(|e| shares_process(&e))
}
fn code(p: &Owned) -> i32 {
    let mut code = 0;
    let _ = unsafe { GetExitCodeProcess(p.0, &mut code) };
    code as i32
}
/// Let a program hold on to the job it is in. It does not know of it, and Windows takes it back when it ends.
fn give(job: &Owned, to: &Owned) {
    let _ = unsafe { DuplicateHandle(GetCurrentProcess(), job.0, to.0, &mut HANDLE::default(), 0, false, DUPLICATE_SAME_ACCESS) };
}
fn inside(job: &Owned, p: &Owned) -> bool {
    let mut is = BOOL(0);
    unsafe { IsProcessInJob(p.0, Some(job.0), &mut is) }.is_ok() && is.as_bool()
}
/// Who was started by whom.
pub(crate) fn parents() -> HashMap<u32, u32> {
    let mut out = HashMap::new();
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Owned) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s.0, &mut e).is_ok();
        while more {
            out.insert(e.th32ProcessID, e.th32ParentProcessID);
            more = Process32NextW(s.0, &mut e).is_ok();
        }
    }
    out
}
fn comes_from(mut pid: u32, from: &HashSet<u32>, parents: &HashMap<u32, u32>) -> bool {
    // Numbers are used again, so this could go round in circles.
    for _ in 0..64 {
        if from.contains(&pid) {
            return true;
        }
        match parents.get(&pid) {
            Some(p) => pid = *p,
            None => return false,
        }
    }
    false
}

/// `smooth --interrupt c|break <number>…`: press Ctrl+C in the windows for text of these programs, seen or not.
pub fn press(args: &[String]) {
    static HEARD: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    unsafe extern "system" fn ours(_: u32) -> BOOL {
        *HEARD.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        HEARD.1.notify_all();
        BOOL(1)
    }
    // Whoever started us may not want to hear it, and that would be handed on to us.
    let _ = unsafe { SetConsoleCtrlHandler(None, false) };
    let how = if args.first().is_some_and(|a| a == "break") { CTRL_BREAK_EVENT } else { CTRL_C_EVENT };
    let mut told = HashSet::new();
    for pid in args.iter().skip(1).filter_map(|p| p.parse::<u32>().ok()) {
        // Several share one, and twice would be twice.
        if pid == 0 || told.contains(&pid) {
            continue;
        }
        unsafe {
            let _ = FreeConsole();
            if AttachConsole(pid).is_err() {
                continue;
            }
            let _ = SetConsoleCtrlHandler(Some(ours), true);
            let mut all = [0; 1024];
            let n = GetConsoleProcessList(&mut all) as usize;
            told.extend(all.iter().take(n));
            told.insert(pid);
            *HEARD.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
            if GenerateConsoleCtrlEvent(how, 0).is_ok() {
                // It comes to us as well, on a thread of its own. Leaving takes our handler away, and without that it would end us
                // before the others are told.
                let heard = HEARD.0.lock().unwrap_or_else(|e| e.into_inner());
                drop(HEARD.1.wait_timeout_while(heard, HEARS, |h| !*h));
            }
            let _ = FreeConsole();
        }
    }
}

/// Where the programs write to.
pub fn dir() -> PathBuf {
    util::data_dir().join("runs")
}
/// The end of what one has written so far.
pub fn tail(file: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = File::open(file)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
        let mut b = vec![];
        f.take(TAIL).read_to_end(&mut b)?;
        if len > TAIL {
            // That one is not whole.
            let at = b.iter().position(|c| *c == b'\n').map_or(0, |n| n + 1);
            b.drain(..at);
        }
        Ok(b)
    };
    lines(&read().unwrap_or_default())
}
/// The beginning and the end, or all of it and nothing if it is short.
pub fn ends(file: &Path) -> (String, String) {
    if file.metadata().map_or(0, |m| m.len()) <= TAIL {
        return (tail(file), String::new());
    }
    let mut b = vec![];
    let _ = File::open(file).and_then(|f| f.take(TAIL / 4).read_to_end(&mut b));
    (lines(&b), tail(file))
}
fn lines(b: &[u8]) -> String {
    let text: Vec<String> = b.split(|c| *c == b'\n').map(|l| std::str::from_utf8(l).map_or_else(|_| old_letters(l), String::from)).collect();
    written(&text.join("\n"))
}
/// Programs of Windows still write with the letters of DOS.
fn old_letters(b: &[u8]) -> String {
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None).max(0) as usize;
        let mut to = vec![0; n];
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut to)).max(0) as usize;
        String::from_utf16_lossy(&to[..n.min(to.len())])
    }
}

/// Whether somebody on this computer answers at a port. Some only do at one of the two addresses.
pub fn answers(port: u16) -> bool {
    let to = [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))];
    to.iter().any(|a| TcpStream::connect_timeout(a, Duration::from_millis(250)).is_ok())
}
/// Until somebody answers. `false` after so many seconds, not counting those the computer has slept, or when told to stop.
pub fn wait_port(port: u16, secs: u32, stop: &AtomicBool) -> bool {
    let mut waited = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) {
        let from = Instant::now();
        if answers(port) {
            return true;
        }
        if waited >= Duration::from_secs(secs.into()) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(350));
        waited += from.elapsed().min(Duration::from_secs(2));
    }
    false
}
/// The process that listens at a port.
pub fn listener(port: u16) -> Option<u32> {
    let at = |p: u32| u16::from_be(p as u16) == port;
    let four = table::<MIB_TCPROW_OWNER_PID>(2).into_iter().find(|r| at(r.dwLocalPort)).map(|r| r.dwOwningPid);
    four.or_else(|| table::<MIB_TCP6ROW_OWNER_PID>(23).into_iter().find(|r| at(r.dwLocalPort)).map(|r| r.dwOwningPid))
}
/// The name of its program, if Windows says.
pub fn holder(port: u16) -> Option<String> {
    util::process_path(listener(port)?).map(|p| p.rsplit('\\').next().unwrap_or(&p).to_string())
}
/// Every port somebody listens at, and the number of the program.
pub(crate) fn listeners() -> Vec<(u16, u32)> {
    let four = table::<MIB_TCPROW_OWNER_PID>(2).into_iter().map(|r| (r.dwLocalPort, r.dwOwningPid));
    let six = table::<MIB_TCP6ROW_OWNER_PID>(23).into_iter().map(|r| (r.dwLocalPort, r.dwOwningPid));
    four.chain(six).map(|(port, pid)| (u16::from_be(port as u16), pid)).collect()
}
/// Those that listen, of one family of addresses. `T` has to be what Windows has for that family.
fn table<T: Copy>(family: u32) -> Vec<T> {
    unsafe {
        let mut size = 0;
        GetExtendedTcpTable(None, &mut size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0);
        // Another one may come in between.
        size += 4096;
        let mut room = vec![0u32; size as usize / 4 + 1];
        if GetExtendedTcpTable(Some(room.as_mut_ptr() as _), &mut size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0) != 0 {
            return vec![];
        }
        // Their number, and then one after the other.
        let most = (room.len() * 4 - 4) / size_of::<T>();
        let first = room.as_ptr().add(1) as *const T;
        (0..(room[0] as usize).min(most)).map(|n| first.add(n).read_unaligned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("smooth-runs-{}", std::process::id())).join(name)
    }
    fn start(line: &str, shell: Shell, name: &str) -> Run {
        Run::start(&Order { line, shell, folder: "", shown: false, alone: false, out: &file(name) }).unwrap()
    }
    fn news(r: &Run, lasts: bool) -> Vec<News> {
        let (tx, rx) = channel();
        r.watch(lasts, |n| tx.send(n).unwrap());
        drop(tx);
        rx.iter().collect()
    }
    const PING: &str = "ping -n 300 127.0.0.1";

    #[test]
    fn a_command_says_how_it_went() {
        let r = start("echo \"yes & no\"& echo two 1>&2& exit 3", Shell::Cmd, "cmd.txt");
        assert_eq!(news(&r, false), [News::Ended(3), News::Gone]);
        assert_eq!(tail(&file("cmd.txt")).replace(' ', "").trim(), "\"yes&no\"\ntwo");
        let r = start("Write-Output \"it's\" 'a \"b\"'; exit 4", Shell::PowerShell, "ps.txt");
        assert_eq!(news(&r, false).iter().filter(|n| **n != News::Ready).collect::<Vec<_>>(), [&News::Ended(4), &News::Gone]);
        assert_eq!(tail(&file("ps.txt")).trim(), "it's\na \"b\"");
        assert!(Run::start(&Order { line: "there-is-no-such-program", shell: Shell::None, folder: "", shown: false, alone: false, out: &file("none.txt") }).is_err());
    }
    /// What somebody has agreed to has to be what runs, to the last sign.
    #[test]
    fn a_proposed_command_arrives_as_it_was_shown() {
        let go = |line: &str, shell, name: &str| {
            let r = Run::start(&Order { line, shell, folder: "", shown: false, alone: true, out: &file(name) }).unwrap();
            let n = news(&r, false);
            (n.iter().find_map(|n| if let News::Ended(c) = n { Some(*c) } else { None }), tail(&file(name)).replace("\r", "").trim_end().to_string())
        };
        // Each line gives back the signs in it that a shell or Windows could have taken for its own, as numbers.
        let odd = r#"a"b""c\"d\\"e\ %PATH% ^& | < > ( ) { } ; , é ż $x `n !x! # @ \"#;
        let line = format!("$t = @'\n{odd}\n'@\n($t.ToCharArray() | ForEach-Object {{ [int]$_ }}) -join ' '");
        let want = odd.encode_utf16().map(|c| c.to_string()).collect::<Vec<_>>().join(" ");
        assert_eq!(go(&line, Shell::PowerShell, "exact.txt"), (Some(0), want));
        assert_eq!(go(r#"echo "a b" 'c' ^& "%%" \"#, Shell::Cmd, "exact-cmd.txt"), (Some(0), r#""a b" 'c' & "%%" \"#.into()));
        assert_eq!(go("cmd /c exit 7", Shell::PowerShell, "code.txt").0, Some(1), "that it went wrong is known");
        assert_eq!(go("exit 7", Shell::Cmd, "code-cmd.txt").0, Some(7));
        // Whoever asks gets no answer, and does not wait for one.
        assert_ne!(go("Read-Host 'Sure?'", Shell::PowerShell, "asks.txt").0, Some(0));
        assert!(go("set /p x=Sure?", Shell::Cmd, "asks-cmd.txt").0.is_some());
    }
    #[test]
    fn a_long_output_is_read_at_both_ends() {
        let f = file("ends.txt");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "a\nb\n").unwrap();
        assert_eq!(ends(&f), ("a\nb\n".into(), String::new()));
        std::fs::write(&f, format!("first\n{}last\n", "x y\n".repeat(TAIL as usize))).unwrap();
        let (a, b) = ends(&f);
        assert!(a.starts_with("first\n") && a.len() <= TAIL as usize / 4 && b.ends_with("last\n"));
    }
    #[test]
    fn what_we_keep_to_ourselves_is_not_handed_on() {
        // Other tests read variables at the same time, but none with this name.
        unsafe { std::env::set_var("SMOOTH_ONLY_OURS", "1") };
        let text = String::from_utf16(&environment()).unwrap();
        assert!(!text.to_uppercase().contains("SMOOTH_ONLY_OURS") && text.to_uppercase().contains("\0SYSTEMROOT=") && text.ends_with("\0\0"));
    }
    #[test]
    fn force_ends_all_of_it_and_nothing_else() {
        let (ours, other) = (start(PING, Shell::Cmd, "force.txt"), start(PING, Shell::None, "other.txt"));
        std::thread::sleep(Duration::from_millis(800));
        assert!(ours.pids().len() >= 2, "{:?}", ours.pids());
        ours.force();
        assert!(!ours.alive() && other.alive());
        assert_eq!(news(&ours, true).last(), Some(&News::Gone));
        other.force();
    }
    #[test]
    fn it_goes_on_without_us_and_is_found_again() {
        let r = start(PING, Shell::Cmd, "again.txt");
        let p = r.program;
        std::thread::sleep(Duration::from_millis(500));
        // As if we had ended: all that we know of it is let go.
        drop(r);
        std::thread::sleep(Duration::from_millis(300));
        assert!(there(p) && !there(Program { since: p.since + 1, ..p }));
        assert!(Run::again(Program { since: p.since + 1, ..p }).is_none());
        let r = Run::again(p).expect("found again");
        assert!(r.pids().len() >= 2, "with all that belongs to it");
        let first = open(p.pid, LOOK).unwrap();
        r.force();
        // It leaves the job a moment before it has ended.
        assert_eq!(unsafe { WaitForSingleObject(first.0, 5000) }, WAIT_OBJECT_0);
        assert!(!there(p), "it has ended");
        assert!(Run::again(p).is_none(), "nothing of it is left");
    }
    /// The first one only starts another and goes, like `docker` or a script with `start` in it.
    #[test]
    fn it_is_found_by_what_it_has_started_when_the_first_one_is_gone() {
        let r = start("start /b ping -n 300 127.0.0.1 & ping -n 2 127.0.0.1 >nul", Shell::Cmd, "children.txt");
        let p = r.program;
        std::thread::sleep(Duration::from_secs(4));
        assert!(!there(p) && r.alive());
        r.hand_on(&r.pids(), &mut HashSet::new());
        drop(r);
        let again = Run::again(p).expect("found by its children");
        assert!(again.first.is_none());
        again.force();
        assert!(!again.alive());
        drop(again);
        std::thread::sleep(Duration::from_millis(300));
        assert!(Run::again(p).is_none());
    }
    /// The helper is this program, which is not `smooth.exe` here. So the keys are pressed by this test in another copy of it.
    #[test]
    #[ignore = "started by the one below"]
    fn press_from_outside() {
        if let Ok(pid) = std::env::var("PRESS_FOR") {
            press(&["c".into(), pid]);
        }
    }
    #[test]
    fn ctrl_c_reaches_a_program_without_a_window() {
        let r = start(PING, Shell::None, "ctrl.txt");
        std::thread::sleep(Duration::from_millis(800));
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--ignored", "--exact", "runs::tests::press_from_outside"]).env("PRESS_FOR", r.program.pid.to_string());
        let _ = c.creation_flags(CREATE_NO_WINDOW.0).output();
        let ended = r.rest(Some(Duration::from_secs(5)));
        r.force();
        assert!(ended);
    }
    #[test]
    fn a_port_is_waited_for_and_its_program_has_a_name() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let go = AtomicBool::new(false);
        assert!(wait_port(port, 1, &go));
        let me = std::env::current_exe().unwrap();
        assert_eq!(listener(port), Some(std::process::id()));
        assert_eq!(holder(port).as_deref(), me.file_name().and_then(|f| f.to_str()));
        drop(l);
        assert!(!wait_port(port, 1, &go) && !wait_port(port, 600, &AtomicBool::new(true)) && holder(port).is_none());
    }
    #[test]
    fn only_the_end_is_read_and_in_any_letters() {
        let f = file("tail.txt");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, [b"first line\n".as_slice(), &b"x".repeat(TAIL as usize), b"\nlast \xc5\xbc\n"].concat()).unwrap();
        assert_eq!(tail(&f), "last ż\n");
        std::fs::write(&f, b"\x81").unwrap();
        assert_eq!(tail(&f).chars().count(), 1);
        assert_eq!(tail(Path::new("there is no such file")), "");
    }
    #[test]
    fn a_tree_of_programs_ends_somewhere() {
        let parents = HashMap::from([(3, 2), (2, 1), (9, 8), (8, 9)]);
        let from = HashSet::from([2]);
        assert!(comes_from(3, &from, &parents) && comes_from(2, &from, &parents));
        assert!(!comes_from(1, &from, &parents) && !comes_from(9, &from, &parents));
    }
}
