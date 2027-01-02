//! Workspaces that start something: what `smooth_core::runs` decides is done here, and what comes of it is told there. Nothing is
//! ended that was not started for one.
use crate::app::{file, App, Tick};
use crate::jobs::{Link, Msg};
use crate::state::*;
use crate::views::topic;
use smooth_core::ai::commands::whose;
use smooth_core::i18n::{pair, tr};
use smooth_core::ours::{Found as Which, Sign};
use smooth_core::runs::{last_lines, Live, News, Program, State as Stands, Todo, Why, Window, Wish};
use smooth_core::steps::{address, file_of, line, new_window, stem, Problem, What as Does, LONGEST};
use smooth_core::workspaces::{Workspace, Workspaces};
use smooth_platform::runs::{self, Order, Run};
use smooth_platform::{util, vault, wins};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RUNNING: &str = "running.json";
/// A second window in this time, and nobody can say which of them is ours.
const ALONE: Duration = Duration::from_millis(700);
/// So many lines of what a program writes are shown.
pub const LINES: usize = 14;
/// No description of a workspace is as long as that.
const LONG: u64 = 1 << 20;

/// What the thread of the interface keeps of them. What can be seen is in `State`.
#[derive(Default)]
pub struct Going {
    /// By the number of the workspace and that of the step.
    programs: HashMap<(u64, u32), Arc<Run>>,
    /// Who waits for a port, and how to tell that it is no longer needed.
    waits: HashMap<(u64, u32), Arc<AtomicBool>>,
    windows: Vec<Awaited>,
}
/// A step whose window has yet to come.
struct Awaited {
    at: (u64, u32, u32),
    app: Target,
    sign: Sign,
    known: HashSet<isize>,
    /// The titles of those it had.
    before: Vec<String>,
    until: Instant,
    seen: Option<Instant>,
}
/// An app to start, and how its windows are known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    /// What Windows is asked to open.
    pub open: String,
    /// The app on the bar, and the name of its program. Empty if not known.
    pub id: String,
    stem: String,
}
/// What was written down about those that ran, as far as it is still there, with their programs.
pub type Found = Vec<(Live, Vec<(u32, Arc<Run>)>)>;

pub fn out_of(id: u64, step: u32) -> PathBuf {
    runs::dir().join(format!("{id}-{step}.txt"))
}
/// The sum of what it starts, for which somebody has to have said yes.
pub fn sum(w: &Workspace) -> String {
    util::sha256(&w.starts())
}
/// What a file says that somebody has chosen: one workspace, on its own or as the only one of a list.
fn given(path: &Path) -> Option<Workspace> {
    let small = path.metadata().is_ok_and(|m| m.len() <= LONG);
    let text = smooth_core::store::text(&std::fs::read(path).ok().filter(|_| small)?)?;
    let mut all: serde_json::Value = serde_json::from_str(&text).ok()?;
    if let Some(list) = all.as_array_mut() {
        all = list.pop().filter(|_| list.is_empty())?;
    }
    // Without a name it gets the one of the file.
    all.as_object_mut()?.entry("name").or_insert_with(|| "".into());
    let mut w: Workspace = serde_json::from_value(all).ok()?;
    // Whoever wrote it cannot say yes to it.
    (w.id, w.accepted) = (0, String::new());
    w.name = Workspaces::named(if w.name.trim().is_empty() { path.file_stem()?.to_str()? } else { &w.name });
    (!(w.steps.is_empty() && w.windows.is_empty()) && w.steps.len() <= Workspaces::STEPS).then_some(w)
}

/// What to say about a step that failed.
pub fn why(w: &Why) -> String {
    match w {
        Why::Ended(Some(code)) => tr("Ended with code {}").replace("{}", &code.to_string()),
        Why::Ended(None) => tr("Stopped").into(),
        Why::NotStarted(t) if t.is_empty() => tr("That did not work").into(),
        Why::NotStarted(t) => t.clone(),
        Why::NoAnswer(port) => tr("No answer at port {}").replace("{}", &port.to_string()),
        Why::Taken(port, who) => {
            let said = tr("Port {} is already in use").replace("{}", &port.to_string());
            if who.is_empty() {
                said
            } else {
                format!("{said} · {who}")
            }
        }
        Why::Raised => tr("Not while Smooth runs as administrator").into(),
    }
}
/// What to say about a step that would.
pub fn problem(p: &Problem) -> String {
    match p {
        Problem::Unknown | Problem::Empty | Problem::Long => tr("Smooth does not understand this step").into(),
        Problem::Folder(f) => tr("There is no folder {}").replace("{}", f),
        Problem::Ands => tr("PowerShell does not know {}. Choose cmd, or make two steps of it").replace("{}", "&&"),
        Problem::Address(a) => tr("{} is not a web address").replace("{}", a),
        Problem::Hidden => tr("There are characters in it that cannot be seen").into(),
    }
}

/// Starts a program and tells what becomes of it, to the end.
fn follow(link: &Link, at: (u64, u32, u32), run: Arc<Run>, lasts: bool) {
    run.watch(lasts, |n| link.send(Msg::Run(at, n)));
}

impl App {
    /// Start a workspace, or show the one that runs. `again`: from the beginning, if nothing of it is alive any more.
    pub fn run_workspace(&mut self, id: u64, again: bool) {
        let Some(w) = self.st.workspaces.by_id(id).cloned() else { return };
        if self.st.live(id).is_some_and(|l| l.alive() || !again && !l.over()) {
            return self.open(What::Run(id), None, None);
        }
        if w.steps.is_empty() {
            return self.put_windows_back(w.name);
        }
        if w.accepted != sum(&w) {
            return self.review(w, vec![]);
        }
        if self.run.hands_off {
            return;
        }
        // A folder can be on a computer that takes its time to answer.
        let link = self.link.clone();
        util::thread("workspace", move || {
            let problems = w.problems(|f| Path::new(f).is_dir());
            link.send(Msg::Checked(Box::new(w), problems));
        });
    }
    pub fn checked(&mut self, w: Workspace, problems: Vec<(u32, Problem)>) {
        let id = w.id;
        // Changed, gone or started while the folders were looked at.
        if self.st.workspaces.by_id(id) != Some(&w) || self.st.live(id).is_some_and(|l| l.alive()) {
            return;
        }
        if !problems.is_empty() {
            return self.review(w, problems);
        }
        // What the last time has written goes when each of them writes again.
        self.st.runs.retain(|l| l.workspace.id != id);
        // A question in the chat would be gone with it.
        if !self.card_shown() {
            self.open(What::Run(id), None, None);
        }
        self.begin_run(w);
    }
    pub fn begin_run(&mut self, w: Workspace) {
        let id = w.id;
        let (live, todo) = Live::begin(w);
        self.st.runs.push(live);
        self.run_on(id, todo);
    }
    fn review(&mut self, workspace: Workspace, problems: Vec<(u32, Problem)>) {
        let accepted = workspace.id != 0 && workspace.accepted == sum(&workspace);
        self.st.review = Some(Review { workspace, problems, accepted });
        self.open(What::Review, None, None);
    }
    /// Somebody has read it and wants it. Nothing starts yet.
    pub fn allow_workspace(&mut self) {
        let Some(Review { mut workspace, .. }) = self.st.review.take() else { return };
        // It may have another name by now, or somebody else has the one that was shown.
        let there = self.st.workspaces.by_id(workspace.id).map(|w| w.name.clone());
        let (new, name) = (there.is_none(), there.unwrap_or_else(|| self.st.workspaces.free(&workspace.name)));
        if std::mem::replace(&mut workspace.name, name.clone()) != name && new {
            let problems = workspace.problems(|_| true);
            return self.review(workspace, problems);
        }
        workspace.accepted = sum(&workspace);
        if !self.st.workspaces.keep(workspace) {
            return self.say(tr("Workspaces"), tr("There is no room for another one"));
        }
        self.workspaces_changed();
        self.open(What::Workspaces, None, None);
    }
    pub fn load_workspace(&mut self) {
        self.close(false);
        let link = self.link.clone();
        util::thread("workspace", move || {
            if let Some(p) = crate::pick::workspace(false) {
                link.send(Msg::Given(given(Path::new(&p)).map(Box::new)));
            }
        });
    }
    pub fn given(&mut self, w: Option<Workspace>) {
        match w {
            Some(mut w) => {
                // Never in the place of one that is there.
                w.name = self.st.workspaces.free(&w.name);
                let problems = w.problems(|_| true);
                self.review(w, problems);
            }
            None => self.say(tr("Workspaces"), tr("That did not work")),
        }
    }
    /// Write one into a file that somebody can read and change.
    pub fn save_workspace(&mut self, id: u64) {
        let Some(mut w) = self.st.workspaces.by_id(id).cloned() else { return };
        w.accepted.clear();
        self.close(false);
        let link = self.link.clone();
        util::thread("workspace", move || {
            if let Some(p) = crate::pick::workspace(true) {
                let text = serde_json::to_vec_pretty(&w).map_err(|e| e.to_string());
                link.send(Msg::Kept(text.and_then(|t| std::fs::write(p, t).map_err(|e| e.to_string()))));
            }
        });
    }

    pub fn wish(&mut self, id: u64, w: Wish) {
        let Some(l) = self.st.live_mut(id) else { return };
        let todo = l.asked(w);
        self.run_on(id, todo);
    }
    /// Something has become of a step.
    pub fn run_news(&mut self, (id, step, turn): (u64, u32, u32), news: News) {
        if let News::Gone = news {
            self.going.programs.remove(&(id, step));
        }
        let Some(l) = self.st.live_mut(id) else { return };
        let failed = |l: &Live| l.stages.iter().filter(|s| matches!(s.state, Stands::Failed(_))).count();
        let before = failed(l);
        let todo = l.heard(step, turn, news);
        let command = whose(id).is_some();
        if failed(l) > before && !command && self.panel() != Some(&What::Run(id)) {
            let l = self.st.live(id).unwrap();
            let title = l.workspace.steps.iter().find(|s| s.id == step).map(|s| s.title()).unwrap_or_default();
            if let (name, Some(Stands::Failed(w))) = (l.workspace.name.clone(), l.stage(step).map(|s| &s.state)) {
                let body = pair(&title, why(w));
                self.say_long(&name, &body, To::Run(id));
            }
        }
        self.run_on(id, todo);
        if command {
            self.command_over(id);
        }
    }
    fn run_on(&mut self, id: u64, todo: Vec<Todo>) {
        for t in todo {
            self.run_step(id, t);
        }
        self.unsaved.running = true;
        self.after(Tick::Save, 100);
        self.dirty |= topic::VIEW | topic::PILL;
        // It opened by itself, so it also goes by itself once there is nothing more to see.
        if self.panel() == Some(&What::Run(id)) && self.st.live(id).is_some_and(|l| !l.starting()) {
            self.later(Tick::RunSeen, 2500);
        }
    }
    /// The panel of a workspace stays while other windows come, as they are what it is about.
    pub fn watches_run(&self) -> bool {
        matches!(self.panel(), Some(What::Run(id)) if self.st.live(*id).is_some_and(Live::starting))
    }
    /// Close it if nobody uses it and nothing went wrong.
    pub fn run_seen(&mut self, active: bool) {
        if let Some(What::Run(id)) = self.panel() {
            if !active && !self.stays_open() && self.st.live(*id).is_none_or(|l| !l.starting() && l.failed().is_none() && !l.resists()) {
                self.close(false);
            }
        }
    }
    fn run_step(&mut self, id: u64, t: Todo) {
        let link = self.link.clone();
        match t {
            Todo::Start(step, turn) => self.start_step(id, step, turn),
            Todo::Cancel(step) => {
                if let Some(stop) = self.going.waits.remove(&(id, step)) {
                    stop.store(true, Relaxed);
                }
                self.going.windows.retain(|w| (w.at.0, w.at.1) != (id, step));
            }
            Todo::Interrupt(step) => {
                let (Some(run), Some(turn)) = (self.going.programs.get(&(id, step)).cloned(), self.turn(id, step)) else { return };
                util::thread("run-stop", move || {
                    if !run.interrupt() {
                        link.send(Msg::Run((id, step, turn), News::Resists));
                    }
                });
            }
            Todo::Force(step) => {
                if let Some(run) = self.going.programs.get(&(id, step)).cloned() {
                    util::thread("run-end", move || run.force());
                }
            }
            Todo::Close(step) => {
                // Windows gives numbers of windows to others as well.
                if let Some(w) = self.st.live(id).and_then(|l| l.stage(step)?.window).filter(ours) {
                    wins::close(w.hwnd as isize);
                }
            }
            Todo::Arrange => {
                if let Some(name) = self.st.live(id).map(|l| l.workspace.name.clone()) {
                    self.arrange_windows(name);
                }
            }
        }
    }
    fn turn(&self, id: u64, step: u32) -> Option<u32> {
        Some(self.st.live(id)?.stage(step)?.turn)
    }
    fn start_step(&mut self, id: u64, step: u32, turn: u32) {
        let Some(l) = self.st.live(id) else { return };
        let Some(s) = l.workspace.steps.iter().find(|s| s.id == step).cloned() else { return };
        let (folder, free, at, link) = (l.workspace.folder_of(&s), l.free_ports(step), (id, step, turn), self.link.clone());
        match s.what {
            Does::Run { line, shell, shown, lasts } => {
                if wins::raised() {
                    return link.send(Msg::Run(at, News::Failed(Why::Raised)));
                }
                util::thread("run", move || {
                    if let Some(port) = free.into_iter().find(|p| runs::answers(*p)) {
                        return link.send(Msg::Run(at, News::Failed(Why::Taken(port, runs::holder(port).unwrap_or_default()))));
                    }
                    match Run::start(&Order { line: &line, shell, folder: &folder, shown, alone: whose(id).is_some(), out: &out_of(id, step) }) {
                        Ok(run) => {
                            let run = Arc::new(run);
                            link.send(Msg::Running(at, run.clone()));
                            follow(&link, at, run, lasts);
                        }
                        Err(e) => link.send(Msg::Run(at, News::Failed(Why::NotStarted(e)))),
                    }
                });
            }
            Does::Port { port, within } => {
                let stop = Arc::new(AtomicBool::new(false));
                self.going.waits.insert((id, step), stop.clone());
                util::thread("port", move || {
                    let there = runs::wait_port(port, within.min(LONGEST), &stop);
                    link.send(Msg::Run(at, if there { News::Ready } else { News::Failed(Why::NoAnswer(port)) }));
                });
            }
            Does::Pause { secs } => util::thread("pause", move || {
                std::thread::sleep(Duration::from_secs(secs.min(LONGEST).into()));
                link.send(Msg::Run(at, News::Ready));
            }),
            Does::App { target, args } => self.start_app(at, &target, &args, folder),
            Does::Pages { browser, urls } => {
                let urls: Vec<String> = urls.iter().filter_map(|u| address(u)).collect();
                match browser {
                    Some(b) => {
                        let words = new_window(&file_of(&b), &urls).unwrap_or(urls);
                        self.start_app(at, &b, &words, String::new());
                    }
                    // Wherever that opens them, it is not for us to close.
                    None => {
                        self.expect();
                        util::thread("launch", move || {
                            let opened = urls.iter().all(|u| util::open(u));
                            link.send(Msg::Run(at, if opened { News::Sent } else { News::Failed(Why::NotStarted(String::new())) }));
                        });
                    }
                }
            }
            Does::Other(_) => link.send(Msg::Run(at, News::Failed(Why::NotStarted(String::new())))),
        }
    }
    fn start_app(&mut self, at: (u64, u32, u32), target: &str, args: &[String], folder: String) {
        let app = aim(&self.st, target);
        let sign = Sign::of(if app.stem.is_empty() { target } else { &app.stem }, args, &folder);
        let until = Instant::now() + Duration::from_secs(sign.wait());
        let known = self.st.wins.iter().map(|w| w.hwnd).chain(wins::all().into_iter().map(util::id)).collect();
        // Also those on other virtual desktops, which the bar may not show and then knows nothing of.
        let had = self.lister.list(true).into_iter().map(|(w, _)| w).filter(|x| app.owns(self.st.owner.get(&x.hwnd).or(Some(&x.aumid)), &x.exe));
        let before = had.map(|x| x.title).collect();
        self.going.windows.push(Awaited { at, app: app.clone(), sign, known, before, until, seen: None });
        self.at(Tick::Runs, until);
        self.expect();
        let (link, args) = (self.link.clone(), line(args));
        util::thread("launch", move || {
            if !util::run_in(&app.open, &args, &folder, false) {
                link.send(Msg::Run(at, News::Failed(Why::NotStarted(String::new()))));
            }
        });
    }
    /// Whose windows have come, and which are gone? Asked when there are others than before.
    pub fn run_windows(&mut self) {
        if self.st.runs.is_empty() {
            return;
        }
        let gone: Vec<_> = self.st.runs.iter().flat_map(|l| l.workspace.steps.iter().zip(&l.stages).map(|(s, g)| (l.workspace.id, s.id, g))).collect();
        let gone: Vec<_> = gone.into_iter().filter(|(.., g)| g.window.is_some_and(|w| !wins::exists(w.hwnd as isize))).map(|(id, step, g)| (id, step, g.turn)).collect();
        for at in gone {
            self.run_news(at, News::Closed);
        }
        let now = Instant::now();
        let mut news = vec![];
        for mut w in std::mem::take(&mut self.going.windows) {
            if self.turn(w.at.0, w.at.1) != Some(w.at.2) || self.st.live(w.at.0).and_then(|l| l.stage(w.at.1)).is_none_or(|s| s.state != Stands::Starting) {
                continue;
            }
            let new: Vec<&wins::Win> = self.st.wins.iter().filter(|x| !w.known.contains(&x.hwnd) && w.app.owns(self.st.owner.get(&x.hwnd), &x.exe)).collect();
            // As they are now: nobody tells when one changes.
            let titles: Vec<String> = new.iter().map(|x| wins::title(x.hwnd)).collect();
            match w.sign.find(&w.before, &titles.iter().map(String::as_str).collect::<Vec<_>>()) {
                Which::One(n) => {
                    let since = *w.seen.get_or_insert(now);
                    if now >= since + ALONE {
                        let one = runs::program(new[n].pid).map(|of| Window { hwnd: new[n].hwnd as i64, of });
                        news.push((w.at, one.map_or(News::Sent, News::Opened)));
                        continue;
                    }
                    self.at(Tick::Runs, since + ALONE);
                }
                // If it does not even start, that is still to be heard.
                Which::Lost if !new.is_empty() => {
                    news.push((w.at, News::Sent));
                    continue;
                }
                _ if now >= w.until => {
                    news.push((w.at, News::Sent));
                    continue;
                }
                _ => {
                    w.seen = None;
                    self.at(Tick::Runs, if new.is_empty() { w.until } else { w.until.min(now + ALONE) });
                }
            }
            self.going.windows.push(w);
        }
        for (at, n) in news {
            self.run_news(at, n);
        }
    }
    pub fn running(&mut self, at: (u64, u32, u32), run: Arc<Run>) {
        let p = run.program;
        self.going.programs.insert((at.0, at.1), run);
        self.run_news(at, News::Started(p));
    }

    /// Show what a program writes, or hide it again. It is read only as long as it can be seen.
    pub fn show_output(&mut self, id: u64, step: u32) {
        let same = self.st.output.take().is_some_and(|o| (o.id, o.step) == (id, step));
        if !same {
            self.st.output = Some(Output { id, step, text: String::new(), size: 0 });
            self.later(Tick::Output, 0);
        }
        self.dirty |= topic::VIEW;
    }
    pub fn read_output(&mut self) {
        let Some((id, step)) = self.st.output.as_ref().map(|o| (o.id, o.step)) else { return };
        if self.panel() != Some(&What::Run(id)) {
            self.st.output = None;
            return;
        }
        let link = self.link.clone();
        util::thread("output", move || {
            let f = out_of(id, step);
            let size = f.metadata().map_or(0, |m| m.len());
            link.send(Msg::Output(Output { id, step, text: last_lines(&runs::tail(&f), LINES), size }));
        });
    }
    pub fn output(&mut self, new: Output) {
        let Some(o) = self.st.output.as_mut().filter(|o| (o.id, o.step) == (new.id, new.step)) else { return };
        if *o != new {
            *o = new;
            self.dirty |= topic::VIEW;
        }
        let (id, step) = (o.id, o.step);
        // Nothing more comes from one that is gone.
        if self.st.live(id).and_then(|l| l.stage(step)).is_some_and(|s| s.program.is_some()) {
            self.later(Tick::Output, 1000);
        }
    }

    /// Nothing of it is alive, and nobody wants to know any more.
    pub fn forget_run(&mut self, id: u64) {
        let Some(n) = self.st.runs.iter().position(|l| l.workspace.id == id && !l.alive()) else { return };
        let l = self.st.runs.remove(n);
        self.going.windows.retain(|w| w.at.0 != id);
        util::thread("runs", move || l.workspace.steps.iter().for_each(|s| drop(std::fs::remove_file(out_of(id, s.id)))));
        self.unsaved.running = true;
        self.after(Tick::Save, 100);
    }
    /// After a start of ours: look for what is still running of what was written down.
    pub fn find_runs(&self) {
        let link = self.link.clone();
        util::thread("runs", move || {
            let all: Vec<Live> = smooth_core::store::load_with(&file(RUNNING), vault::unseal);
            let mut found: Found = vec![];
            for l in all {
                let programs: Vec<(u32, Program)> = l.workspace.steps.iter().zip(&l.stages).filter_map(|(s, g)| Some((s.id, g.program?))).collect();
                let here: Vec<(u32, Arc<Run>)> = programs.into_iter().filter_map(|(s, p)| Some((s, Arc::new(Run::again(p)?)))).collect();
                if let Some(l) = l.found_again(|p| here.iter().any(|h| h.1.program == p), |w| ours(&w)) {
                    found.push((l, here));
                }
            }
            // What the others have written, nobody reads any more.
            let kept: HashSet<PathBuf> = found.iter().flat_map(|(l, _)| l.workspace.steps.iter().map(|s| out_of(l.workspace.id, s.id))).collect();
            for f in std::fs::read_dir(runs::dir()).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| !kept.contains(f)) {
                let _ = std::fs::remove_file(f);
            }
            link.send(Msg::Found(found));
        });
    }
    pub fn found_runs(&mut self, found: Found) {
        for (l, here) in found {
            let id = l.workspace.id;
            // Somebody was faster.
            if self.st.live(id).is_some() {
                continue;
            }
            for (step, run) in here {
                let Some(turn) = l.stage(step).map(|s| s.turn) else { continue };
                let lasts = l.workspace.steps.iter().any(|s| s.id == step && s.what.lasts());
                self.going.programs.insert((id, step), run.clone());
                let link = self.link.clone();
                util::thread("run", move || follow(&link, (id, step, turn), run, lasts));
            }
            self.st.runs.push(l);
            self.command_found(id);
        }
        self.unsaved.running = true;
        self.after(Tick::Save, 400);
        self.dirty |= topic::VIEW | topic::PILL;
    }
}

/// Whether it is still the window that came then.
fn ours(w: &Window) -> bool {
    let h = w.hwnd as isize;
    wins::exists(h) && wins::pid(util::hwnd(h)) == w.of.pid && runs::there(w.of)
}

/// Which app is meant by its id, its name or its file.
pub fn aim(st: &State, target: &str) -> Target {
    let target = target.trim().trim_matches('"');
    let called = file_of(target);
    if target.contains(":\\") {
        return Target { open: target.into(), id: String::new(), stem: called };
    }
    let by = |f: &dyn Fn(&smooth_platform::apps::App) -> bool| st.apps.iter().find(|a| f(a));
    let named = by(&|a| a.id == target).or_else(|| by(&|a| a.name.eq_ignore_ascii_case(target))).or_else(|| by(&|a| !a.shared && !a.target.is_empty() && stem(&a.target) == called));
    match named {
        // By its program it takes arguments and a folder.
        Some(a) if !a.shared && a.target.to_lowercase().ends_with(".exe") => Target { open: a.target.clone(), id: a.id.clone(), stem: stem(&a.target) },
        Some(a) if a.id.starts_with("steam:") => Target { open: a.id.clone(), id: a.id.clone(), stem: String::new() },
        Some(a) => Target { open: format!("shell:AppsFolder\\{}", a.id), id: a.id.clone(), stem: String::new() },
        None => Target { open: if stem(target) == called { target.into() } else { called.clone() }, id: String::new(), stem: called },
    }
}
impl Target {
    fn owns(&self, owner: Option<&String>, exe: &str) -> bool {
        !self.id.is_empty() && owner == Some(&self.id) || !self.stem.is_empty() && stem(exe) == self.stem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_platform::apps::App as Installed;

    #[test]
    fn an_app_is_known_by_what_people_call_it() {
        let mut st = crate::ui::tests::state();
        let app = |id: &str, name: &str, target: &str, shared| Installed { id: id.into(), name: name.into(), target: target.into(), shared, ..Default::default() };
        st.apps = vec![
            app("Microsoft.VisualStudioCode", "Visual Studio Code", r"C:\Apps\Code.exe", false),
            app("Chrome", "Google Chrome", r"C:\Apps\chrome.exe", false),
            app("Chrome._crx_x", "Mail", r"C:\Apps\chrome.exe", true),
            app("Calculator!App", "Calculator", "", false),
        ];
        for called in ["code", "VS Code", "visual studio code", "Microsoft.VisualStudioCode", "Code.exe"] {
            assert_eq!(aim(&st, called).open, r"C:\Apps\Code.exe", "{called}");
        }
        assert_eq!(aim(&st, "chrome").id, "Chrome");
        assert_eq!(aim(&st, "calculator").open, r"shell:AppsFolder\Calculator!App");
        assert_eq!(aim(&st, "mail"), Target { open: r"shell:AppsFolder\Chrome._crx_x".into(), id: "Chrome._crx_x".into(), stem: String::new() });
        let other = aim(&st, r"C:\Tools\db.exe");
        assert!(other.owns(None, r"C:\Tools\DB.exe") && !other.owns(Some(&"Chrome".into()), r"C:\Apps\chrome.exe"));
        assert!(!aim(&st, "calculator").owns(None, ""), "nobody knows whose that is");
    }
    #[test]
    fn a_file_brings_one_workspace_that_nobody_has_said_yes_to() {
        let f = std::env::temp_dir().join(format!("Shop {}.json", std::process::id()));
        let read = |t: &str| {
            std::fs::write(&f, t).unwrap();
            given(&f)
        };
        let w = read(r#"{"id":4,"accepted":"yes","steps":[{"do":"run","line":"npm run dev","lasts":true}]}"#).unwrap();
        assert!(w.id == 0 && w.accepted.is_empty() && w.name.starts_with("Shop ") && w.steps.len() == 1);
        assert_eq!(read(r#"[{"name":"A","steps":[{"do":"pause","secs":1}]}]"#).unwrap().name, "A");
        assert!(read(r#"[{"name":"A","steps":[]},{"name":"B","steps":[{"do":"pause","secs":1}]}]"#).is_none());
        assert!(read(r#"{"name":"A"}"#).is_none() && read("no").is_none() && read("").is_none());
        let _ = std::fs::remove_file(f);
    }
    #[test]
    fn whatever_went_wrong_has_words() {
        assert_eq!(why(&Why::Ended(Some(1))), "Ended with code 1");
        assert_eq!(why(&Why::Taken(3000, "node.exe".into())), "Port 3000 is already in use · node.exe");
        assert_eq!(problem(&Problem::Ands), "PowerShell does not know &&. Choose cmd, or make two steps of it");
    }
}
