//! A workspace out of what is open right now. What Windows says about it comes as facts (`Raw`); here it becomes steps, each with what it
//! is known from and how sure that is. Nothing in here looks at the computer, starts something or sends something.
mod names;
pub mod sort;
mod tasks;
mod web;

pub use names::{choose, Choice, Known};
pub use tasks::{opened, Opened};
pub use web::{clean, frame, from_file, Bar, Frame};

use crate::ai::commands::{check, Command, Warning};
use crate::secrets;
use crate::steps::{is_browser, stem, Shell, Step, What};
use crate::workspaces::{Place, Workspace};

/// A window as Windows describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    /// The app on the bar, what it is called, and how a step names it.
    pub app: String,
    pub name: String,
    pub target: String,
    pub exe: String,
    pub aumid: String,
    pub title: String,
    pub pid: u32,
    /// The old kind of window for programs without one. Its number is that of the program in it.
    pub console: bool,
    pub place: Option<Place>,
    /// What the frame of a browser says.
    pub bar: Bar,
    /// What a window of the Explorer shows.
    pub folders: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    /// When it was started, in any unit; 0 if nobody knows.
    pub since: u64,
    pub exe: String,
    /// Its whole command line; empty if Windows does not tell.
    pub line: String,
}
/// Everything that was found, before anybody has thought about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raw {
    /// From the front to the back.
    pub windows: Vec<Window>,
    pub processes: Vec<Process>,
    /// Who listens where: the port and the number of the program.
    pub ports: Vec<(u16, u32)>,
    /// What editors have written down about their own windows, with the name of the program.
    pub editors: Vec<(String, Opened)>,
}

/// Where something is known from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Window,
    Title,
    /// The list an editor keeps.
    List,
    Command,
    Address,
    Explorer,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// There may be a password in it.
    Secret,
    /// Something that looked like a key was taken off the address.
    Cut,
    /// Nobody knows in which folder it works.
    NoFolder,
    /// Nobody can say what it does, and whether it is to be started again.
    Unclear,
    /// Reasons to read it twice.
    Risky(Vec<Warning>),
    /// It could not be told whether the window is a private one, so its address was left alone.
    Unsure,
    /// An AI thinks that it is about something else.
    Aside,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its `id` is the number of the item, and its folder is a whole path.
    pub step: Step,
    pub app: String,
    pub places: Vec<Place>,
    pub from: From,
    /// It was read somewhere and not guessed.
    pub sure: bool,
    /// Where it answers, if it is a server.
    pub port: Option<u16>,
    /// The titles of other tabs in those windows. They are only shown.
    pub tabs: Vec<String>,
    pub notes: Vec<Note>,
    pub on: bool,
    /// What an AI says it belongs to.
    pub group: String,
    /// Somebody has written the name.
    pub named: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub items: Vec<Item>,
    /// Private windows, of which nothing was taken.
    pub private: usize,
}

const EDITORS: [&str; 6] = ["code", "code - insiders", "cursor", "windsurf", "vscodium", "codium"];
const TERMINALS: [&str; 9] = ["windowsterminal", "windowsterminalpreview", "wezterm-gui", "alacritty", "mintty", "hyper", "tabby", "conemu", "conemu64"];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Editor,
    Terminal,
    Browser,
    Explorer,
    Other,
}
impl Window {
    pub fn sort(&self) -> Sort {
        let program = stem(&self.exe);
        match program.as_str() {
            p if EDITORS.contains(&p) => Sort::Editor,
            p if self.console || TERMINALS.contains(&p) => Sort::Terminal,
            // An app made of a page has a window of the browser, and a name of its own.
            p if is_browser(p) && !self.app.contains("_crx_") => Sort::Browser,
            "explorer" => Sort::Explorer,
            _ => Sort::Other,
        }
    }
}

impl Item {
    fn new(w: &Window, what: What, from: From, sure: bool) -> Item {
        let step = Step { name: w.name.clone(), ..Step::new(what) };
        Item { step, app: w.app.clone(), places: w.place.iter().cloned().collect(), from, sure, port: None, tabs: vec![], notes: vec![], on: true, group: String::new(), named: false }
    }
    /// Looks at what it starts and decides whether it can be ticked before anybody has read it.
    fn judge(&mut self) {
        self.notes.retain(|n| !matches!(n, Note::Secret | Note::NoFolder | Note::Risky(_)));
        if !secrets::parts(&self.step.whole()).is_empty() || secrets::looks_secret(&self.step.whole()) {
            self.notes.push(Note::Secret);
        }
        if let What::Run { line, shell, .. } = &self.step.what {
            // For what is started without a shell nothing else is looked at.
            let shell = if *shell == Shell::None { Shell::Cmd } else { *shell };
            let c = Command { line: line.clone(), folder: self.step.folder.clone().unwrap_or_default(), shell, shown: false, lasts: false, why: String::new() };
            match check(&c) {
                Ok(v) if v.is_empty() => {}
                Ok(v) => self.notes.push(Note::Risky(v)),
                Err(_) => self.notes.push(Note::Risky(vec![])),
            }
            if self.step.folder.is_none() {
                self.notes.push(Note::NoFolder);
            }
        }
        // To fetch something is what most servers do.
        let usual = |v: &[Warning]| !v.is_empty() && v.iter().all(|w| matches!(w, Warning::Internet | Warning::Installs | Warning::Local));
        self.on = !self.notes.iter().any(|n| match n {
            Note::Secret | Note::NoFolder | Note::Unclear | Note::Aside => true,
            Note::Risky(v) => !usual(v),
            Note::Cut | Note::Unsure => false,
        });
    }
    /// Somebody has written something else there, and has read it by doing so.
    pub fn corrected(&mut self, step: Step) {
        if step == self.step {
            return;
        }
        self.named |= step.name != self.step.name;
        self.sure |= step.folder != self.step.folder;
        self.notes.retain(|n| !matches!(n, Note::Aside | Note::Unclear));
        self.step = step;
        self.judge();
        self.on = true;
    }
    fn local(&self) -> impl Iterator<Item = u16> + '_ {
        let urls: &[String] = if let What::Pages { urls, .. } = &self.step.what { urls } else { &[] };
        urls.iter().filter_map(|u| web::local(u))
    }
}

/// `there` says whether there is such a file or folder. It is only asked about whole paths.
pub fn found(raw: &Raw, there: &dyn Fn(&str) -> bool) -> Found {
    let mut out = Found::default();
    let pages: Vec<u16> = raw.windows.iter().filter_map(|w| if let Bar::Page { address, .. } = &w.bar { web::local(&clean(address)?.0) } else { None }).collect();
    let (terminals, jobs) = tasks::find(raw, &pages, there);
    let mut items: Vec<Item> = vec![];
    let mut add = |new: Item| match items.iter_mut().find(|i| i.step.what == new.step.what && i.step.folder == new.step.folder) {
        Some(i) => {
            i.places.extend(new.places);
            i.tabs.extend(new.tabs);
        }
        None => items.push(new),
    };
    let projects = tasks::projects(raw);
    for (n, w) in raw.windows.iter().enumerate() {
        let plain = || What::App { target: w.target.clone(), args: vec![] };
        match w.sort() {
            Sort::Editor => {
                let (args, from, sure) = match &projects[n] {
                    Some((o, sure)) => (o.args(), From::List, *sure),
                    None => (vec![], From::Window, true),
                };
                add(Item::new(w, What::App { target: stem(&w.exe), args }, from, sure));
            }
            Sort::Browser => match &w.bar {
                Bar::Private => out.private += 1,
                Bar::Page { address, others } => {
                    let cleaned = clean(address);
                    let (what, from) = match &cleaned {
                        Some((url, _)) => (What::Pages { browser: Some(stem(&w.exe)), urls: vec![url.clone()] }, From::Address),
                        None => (plain(), From::Window),
                    };
                    let mut i = Item::new(w, what, from, true);
                    i.tabs.clone_from(others);
                    i.notes.extend(cleaned.filter(|c| c.1).map(|_| Note::Cut));
                    add(i);
                }
                bar => {
                    let mut i = Item::new(w, plain(), From::Window, true);
                    i.notes.extend((*bar == Bar::Unsure).then_some(Note::Unsure));
                    add(i);
                }
            },
            Sort::Explorer => {
                for f in &w.folders {
                    add(Item::new(w, What::App { target: "explorer".into(), args: vec![f.clone()] }, From::Explorer, true));
                }
                if w.folders.is_empty() {
                    add(Item::new(w, What::App { target: "explorer".into(), args: vec![] }, From::Window, true));
                }
            }
            // What runs in it says more, see below.
            Sort::Terminal => {}
            Sort::Other => {
                // Only programs that say a whole path mean one.
                let file = tasks::path_in(&w.title, there).filter(|_| crate::steps::shares_process(&w.exe));
                let from = if file.is_some() { From::Title } else { From::Window };
                add(Item::new(w, What::App { target: w.target.clone(), args: file.into_iter().collect() }, from, true));
            }
        }
    }
    terminals.into_iter().chain(jobs).for_each(&mut add);
    // Those of the same kind stay as they were found: windows from the front, servers from the oldest.
    items.sort_by_key(|i| match &i.step.what {
        What::App { target, .. } if EDITORS.contains(&target.as_str()) => 0,
        What::Run { .. } if i.port.is_some() => 1,
        What::Run { .. } => 2,
        What::Pages { .. } => 3,
        _ => 4,
    });
    for (i, n) in items.iter_mut().zip(1..) {
        i.step.id = n;
        let on = i.on;
        i.judge();
        i.on &= on;
    }
    out.items = items;
    out
}

/// Whether the workspace starts that already.
pub fn already(was: &Workspace, i: &Item) -> bool {
    let same = |a: &str, b: &str| a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'));
    was.steps.iter().any(|s| {
        // Without a folder of its own an app works in that of the workspace, which says nothing about it.
        let here = !matches!(s.what, What::Run { .. }) || i.step.folder.as_deref().is_some_and(|f| same(f, &was.folder_of(s)));
        here && match (&s.what, &i.step.what) {
            (What::Run { line: a, .. }, What::Run { line: b, .. }) => a.trim() == b.trim(),
            (What::Pages { browser: a, urls: u }, What::Pages { browser: b, urls: v }) => {
                let whole = |all: &[String]| all.iter().map(|u| crate::steps::address(u).unwrap_or_else(|| u.clone())).collect::<Vec<_>>();
                whole(u) == whole(v) && (a.is_none() || a.as_deref().map(crate::steps::file_of) == b.as_deref().map(crate::steps::file_of))
            }
            (What::App { target: a, args: x }, What::App { target: b, args: y }) => {
                let about = |args: &[String]| args.iter().filter(|a| !a.starts_with('-')).cloned().collect::<Vec<_>>();
                let inside = |v: Vec<String>| v.into_iter().map(|p| if p == "." { was.folder_of(s) } else { p }).collect::<Vec<_>>();
                let (x, y) = (inside(about(x)), about(y));
                crate::steps::file_of(a) == crate::steps::file_of(b) && x.len() == y.len() && x.iter().zip(&y).all(|(a, b)| same(a, b))
            }
            (a, b) => a == b,
        }
    })
}
/// What is ticked, in its order, but no page before the server it is about.
fn arranged<'a>(chosen: Vec<&'a Item>) -> Vec<&'a Item> {
    let mut out: Vec<&Item> = vec![];
    let mut late: Vec<&Item> = vec![];
    for (n, i) in chosen.iter().enumerate() {
        let comes = |i: &Item, n: usize| i.local().any(|p| chosen[n..].iter().any(|s| s.port == Some(p)));
        if comes(i, n) {
            late.push(i);
            continue;
        }
        out.push(i);
        let (now, still) = late.into_iter().partition(|l| !comes(l, n + 1));
        late = still;
        out.extend::<Vec<&Item>>(now);
    }
    out
}
/// The workspace with what is ticked. What `was` has in it stays as it is and comes first. The ports of the servers are waited for before
/// the first page.
pub fn build(items: &[Item], name: &str, was: &Workspace) -> Workspace {
    let chosen: Vec<&Item> = items.iter().filter(|i| i.on).collect();
    let mut w = Workspace { name: name.trim().into(), ..was.clone() };
    let mut ports: Vec<u16> = vec![];
    let wait = |w: &mut Workspace, ports: &mut Vec<u16>| {
        for port in ports.drain(..) {
            let what = What::Port { port, within: 60 };
            if !w.steps.iter().any(|s| matches!(s.what, What::Port { port: p, .. } if p == port)) {
                w.steps.push(Step::new(what));
            }
        }
    };
    for i in arranged(chosen.iter().copied().filter(|i| !already(was, i)).collect()) {
        if matches!(i.step.what, What::Pages { .. }) {
            wait(&mut w, &mut ports);
        }
        w.steps.push(Step { id: 0, ..i.step.clone() });
        ports.extend(i.port);
    }
    wait(&mut w, &mut ports);
    let places: Vec<Place> = chosen.iter().flat_map(|i| i.places.iter().cloned()).collect();
    w.windows.retain(|p| !places.iter().any(|n| n.app == p.app));
    w.windows.extend(places);
    w
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn window(exe: &str, title: &str, pid: u32) -> Window {
        let place = Place { app: stem(exe), screen: "a".into(), at: [0.0, 0.0, 0.5, 1.0], maximized: false, minimized: false };
        Window { app: stem(exe), name: stem(exe), target: stem(exe), exe: exe.into(), title: title.into(), pid, place: Some(place), ..Default::default() }
    }
    pub fn process(pid: u32, parent: u32, exe: &str, line: &str) -> Process {
        Process { pid, parent, since: pid.into(), exe: exe.into(), line: line.into() }
    }
    pub fn page(exe: &str, address: &str) -> Window {
        Window { bar: Bar::Page { address: address.into(), others: vec!["Docs".into()] }, ..window(exe, "A page", 9) }
    }
    pub const NODE: &str = r"C:\Program Files\nodejs\node.exe";
    pub const POWER: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    /// An editor, two servers in a terminal and a page, as somebody has it in the evening.
    pub fn evening() -> Raw {
        let opened = opened(r#"{"windowsState":{"lastActiveWindow":{"folder":"file:///c%3A/shop"},"openedWindows":[{"folder":"file:///c%3A/shop"},{"folder":"file:///d%3A/blog"}]}}"#);
        Raw {
            windows: vec![
                window(r"C:\Apps\Code.exe", "views.py - shop - Visual Studio Code", 2),
                window(r"C:\Apps\WindowsTerminal.exe", "Windows PowerShell", 10),
                page(r"C:\Apps\chrome.exe", "localhost:5173"),
                window(r"C:\Windows\notepad.exe", "a", 30),
                window(r"C:\Windows\notepad.exe", "b", 31),
            ],
            processes: vec![
                process(10, 1, r"C:\Apps\WindowsTerminal.exe", ""),
                process(11, 10, POWER, "powershell.exe"),
                process(12, 11, NODE, r#""C:\Program Files\nodejs\node.exe" "C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js" run dev"#),
                process(13, 12, r"C:\Windows\System32\cmd.exe", r"C:\Windows\system32\cmd.exe /d /s /c vite"),
                process(14, 13, NODE, r#""node" "C:\shop\client\node_modules\.bin\\..\vite\bin\vite.js""#),
                process(15, 10, POWER, "powershell.exe"),
                process(16, 15, r"C:\Python\python.exe", r#""C:\Python\python.exe" manage.py runserver 8000"#),
                process(17, 16, r"C:\Python\python.exe", r#"C:\Python\python.exe manage.py runserver 8000"#),
            ],
            ports: vec![(24678, 14), (5173, 14), (8000, 17), (80, 4)],
            editors: opened.into_iter().map(|o| ("code".to_string(), o)).collect(),
        }
    }
    pub fn disk(p: &str) -> bool {
        [r"C:\shop", r"C:\shop\manage.py", r"C:\shop\client", r"C:\shop\client\package.json", r"D:\blog"].iter().any(|f| f.eq_ignore_ascii_case(p))
    }
    pub fn whole(w: &Workspace) -> Vec<String> {
        w.steps.iter().map(|s| format!("{}{}", s.whole(), s.folder.as_deref().map(|f| format!(" @ {f}")).unwrap_or_default())).collect()
    }

    #[test]
    fn what_is_open_becomes_a_workspace() {
        let f = found(&evening(), &disk);
        assert!(f.items.iter().filter(|i| i.step.what != What::App { target: "windowsterminal".into(), args: vec![] }).all(|i| i.on), "{:#?}", f.items);
        let w = build(&f.items, " Shop ", &Workspace::default());
        assert_eq!(w.name, "Shop");
        assert_eq!(
            whole(&w),
            [r"code -n C:\shop", r"npm run dev @ C:\shop\client", r"python manage.py runserver 8000 @ C:\shop", "localhost:5173", "localhost:8000", "chrome http://localhost:5173", "notepad",]
        );
        assert!(w.steps[1].what.lasts() && w.problems(disk).is_empty(), "{:?}", w.problems(disk));
        // Two windows of the same are started once and have two places. The terminal is not needed: what ran in it starts without it.
        assert_eq!(w.windows.iter().map(|p| p.app.as_str()).collect::<Vec<_>>(), ["code", "chrome", "notepad", "notepad"]);
    }
    #[test]
    fn what_is_not_clear_waits_for_a_tick() {
        let mut raw = Raw { windows: vec![window(r"C:\Apps\WindowsTerminal.exe", "", 10)], processes: vec![process(10, 1, "wt", ""), process(11, 10, POWER, "powershell.exe")], ..Default::default() };
        let lines = [
            (r"C:\x\stripe.exe", concat!("stripe listen --api-key sk_", "test_a7Kq2Zx9Lm4Tb8Wd1Rf6a7Kq"), Note::Secret),
            (r"C:\x\git.exe", "git push --force", Note::Risky(vec![Warning::Loses, Warning::Internet])),
            (r"C:\x\vim.exe", "vim notes.txt", Note::Unclear),
            (r"C:\x\deno.exe", "deno serve main.ts", Note::NoFolder),
        ];
        raw.processes.extend(lines.iter().zip(20..).map(|(l, n)| process(n, 11, l.0, l.1)));
        let f = found(&raw, &disk);
        for (_, line, note) in lines {
            let i = f.items.iter().find(|i| i.step.whole().contains(line.split(' ').nth(1).unwrap())).unwrap_or_else(|| panic!("{line}: {f:#?}"));
            assert!(!i.on && i.notes.contains(&note), "{line}: {:?}", i.notes);
        }
        assert!(build(&f.items.iter().filter(|i| matches!(i.step.what, What::Run { .. })).cloned().collect::<Vec<_>>(), "x", &Workspace::default()).steps.is_empty());
        // To say where it works is enough.
        let mut i = f.items.iter().find(|i| i.step.whole().contains("deno")).unwrap().clone();
        i.corrected(Step { folder: Some(r"C:\shop".into()), ..i.step.clone() });
        assert!(i.on && i.notes.is_empty() && i.sure && !i.named);
    }
    #[test]
    fn nothing_of_a_private_window_is_taken() {
        let mut raw = evening();
        raw.windows.push(Window { bar: Bar::Private, ..window(r"C:\Apps\msedge.exe", "Secret thing", 50) });
        raw.windows.push(Window { bar: Bar::Unsure, ..window(r"C:\Apps\vivaldi.exe", "Other thing", 51) });
        let f = found(&raw, &disk);
        assert_eq!(f.private, 1);
        assert!(!format!("{f:?}").contains("Secret thing") && !f.items.iter().any(|i| i.app == "msedge"));
        let v = f.items.iter().find(|i| i.app == "vivaldi").unwrap();
        assert!(v.notes == [Note::Unsure] && matches!(v.step.what, What::App { .. }));
    }
    #[test]
    fn a_key_in_an_address_does_not_stay() {
        let f = found(&Raw { windows: vec![page("chrome.exe", "example.com/a?token=abc&x=1")], ..Default::default() }, &disk);
        assert_eq!(f.items[0].step.whole(), "chrome https://example.com/a?x=1");
        assert!(f.items[0].on && f.items[0].notes == [Note::Cut]);
    }
    #[test]
    fn a_second_time_adds_nothing() {
        let f = found(&evening(), &disk);
        let w = build(&f.items, "Shop", &Workspace::default());
        assert_eq!(build(&f.items, "Shop", &w), w);
        // What is written by hand in another way means the same.
        let mine: Workspace = serde_json::from_str(
            r#"{"id":4,"name":"Shop","folder":"C:\\shop","windows":[{"app":"mail","screen":"a","at":[0,0,1,1]},{"app":"code","screen":"b","at":[0,0,1,1]}],"steps":[{"id":7,"do":"app","target":"VS Code","args":["."]},
            {"id":8,"do":"run","line":"npm run dev","lasts":true,"folder":"client"},{"id":9,"do":"pages","urls":["localhost:5173"]}]}"#,
        )
        .unwrap();
        let w = build(&f.items, "Shop", &mine);
        assert_eq!(w.steps[..3], mine.steps[..]);
        assert_eq!(whole(&w)[3..], [r"python manage.py runserver 8000 @ C:\shop", "notepad", "localhost:8000"]);
        assert!(w.id == 4 && w.windows.iter().filter(|p| p.app == "code").count() == 1 && w.windows.iter().any(|p| p.app == "mail"));
    }
    #[test]
    fn no_page_comes_before_its_server() {
        let mut items = found(&evening(), &disk).items;
        items.reverse();
        let all = whole(&build(&items, "x", &Workspace::default()));
        let at = |t: &str| all.iter().position(|s| s.starts_with(t)).unwrap();
        assert!(at("npm") < at("localhost:5173") && at("localhost:5173") < at("chrome"), "{all:?}");
    }
}
