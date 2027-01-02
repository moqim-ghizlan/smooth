//! A workspace that was started, as a machine that only decides: it is told what has happened and says what to do next. So everything
//! that can go wrong halfway can be tried out without starting a single program.
//!
//! The steps go in order. One that fails stops the rest and leaves alone what runs already, and nothing is ever started again
//! by itself: a server that falls over and over would hide why.
use crate::steps::{file_of, What};
use crate::workspaces::Workspace;
use serde::{Deserialize, Serialize};

/// A program by its number and the time it was started. Windows uses the numbers again, so one of the two proves nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Program {
    pub pid: u32,
    pub since: u64,
}
/// A window that came because of a step, and the program it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub hwnd: i64,
    pub of: Program,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum State {
    /// Its turn has not come.
    Waiting,
    /// It is being started, or what it waits for is not there yet.
    Starting,
    /// A server that is up.
    Running,
    Done,
    /// It was started, and nothing more is known.
    Sent,
    Skipped,
    /// It was asked to end.
    Stopping,
    Stopped,
    Failed(Why),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Why {
    /// It has ended, and should not have, or not like that. The code is missing if nobody was there to see it.
    Ended(Option<i32>),
    /// What Windows said instead of starting it.
    NotStarted(String),
    /// Nobody answered at that port in time.
    NoAnswer(u16),
    /// Somebody answers at that port already, perhaps with a name: most likely what was not stopped last time, and then it would
    /// look as if all was well while an old version is on show.
    Taken(u16, String),
    /// Smooth has the rights of an administrator, and what it starts would have them too.
    Raised,
}

/// How far one step is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub state: State,
    /// How often it was started. News about an earlier time may come late.
    pub turn: u32,
    /// There while something of it is alive, be it only what it has started itself.
    pub program: Option<Program>,
    /// What it ended with, while something it has started goes on.
    #[serde(default)]
    ended: Option<i32>,
    /// It was asked to end and is still there.
    #[serde(default)]
    pub resists: bool,
    /// The time for it is over, but a server is still running that may only be slow. So the waiting goes on.
    #[serde(default)]
    pub late: bool,
    /// Start it once more when it has ended.
    #[serde(default)]
    again: bool,
    pub window: Option<Window>,
    /// That was asked to close. It may have a question first.
    #[serde(default)]
    pub closing: bool,
}
impl Stage {
    fn new() -> Stage {
        Stage { state: State::Waiting, turn: 0, program: None, ended: None, resists: false, late: false, again: false, window: None, closing: false }
    }
}

/// What has become of a step.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Started(Program),
    /// The server is still there after a moment, the port answers, the pause is over.
    Ready,
    /// Its window is there.
    Opened(Window),
    /// It is on its way, and nobody will hear more about it.
    Sent,
    /// The program has ended with this code. What it has started may go on.
    Ended(i32),
    /// Nothing of it is left.
    Gone,
    Failed(Why),
    /// It was asked to end and did not.
    Resists,
    /// Its window is gone.
    Closed,
}
/// What the user wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// End the servers, and nothing else.
    Stop,
    /// The same, and close the windows that came because of the workspace, as with their cross.
    Close,
    /// End what does not want to. Somebody has said yes to that.
    Force,
    /// Start a step again, after it has ended if it runs.
    Again(u32),
    Skip(u32),
    StopOne(u32),
}
/// What to do now, each about the step with that number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Todo {
    /// The second number is the turn, and comes back with the news.
    Start(u32, u32),
    /// Nobody waits for the port, the window or the end of the pause any more.
    Cancel(u32),
    Interrupt(u32),
    Force(u32),
    Close(u32),
    /// Everything is there: put the windows where they belong.
    Arrange,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// As it was when it was started. It may have been changed since.
    pub workspace: Workspace,
    /// One for each step.
    pub stages: Vec<Stage>,
    /// Somebody has stopped it, so nothing follows.
    stopped: bool,
    arranged: bool,
}

impl Live {
    pub fn begin(workspace: Workspace) -> (Live, Vec<Todo>) {
        let stages = workspace.steps.iter().map(|_| Stage::new()).collect();
        let mut l = Live { workspace, stages, stopped: false, arranged: false };
        let todo = l.go_on();
        (l, todo)
    }
    fn at(&self, step: u32) -> Option<usize> {
        self.workspace.steps.iter().position(|s| s.id == step).filter(|n| *n < self.stages.len())
    }
    fn what(&self, n: usize) -> &What {
        &self.workspace.steps[n].what
    }
    pub fn stage(&self, step: u32) -> Option<&Stage> {
        self.at(step).map(|n| &self.stages[n])
    }
    fn start(&mut self, n: usize) -> Todo {
        let s = &mut self.stages[n];
        *s = Stage { state: State::Starting, turn: s.turn + 1, ..Stage::new() };
        Todo::Start(self.workspace.steps[n].id, s.turn)
    }
    /// Start whatever has its turn now.
    fn go_on(&mut self) -> Vec<Todo> {
        let mut out = vec![];
        if self.stopped {
            return out;
        }
        for n in 0..self.stages.len() {
            match self.stages[n].state {
                State::Waiting => {
                    // Two that wait for a window of the same app would take it from each other.
                    let app = |n: usize| self.what(n).app().map(|a| file_of(&a));
                    let taken = app(n).is_some_and(|a| (0..n).any(|m| self.stages[m].state == State::Starting && app(m).as_ref() == Some(&a)));
                    if taken {
                        return out;
                    }
                    out.push(self.start(n));
                    if self.workspace.steps[n].waits {
                        return out;
                    }
                }
                State::Starting if self.workspace.steps[n].waits => return out,
                State::Failed(_) | State::Stopping | State::Stopped => return out,
                _ => {}
            }
        }
        let there = self.stages.iter().all(|s| s.state != State::Starting);
        if there && !self.workspace.windows.is_empty() && !std::mem::replace(&mut self.arranged, true) {
            out.push(Todo::Arrange);
        }
        out
    }

    pub fn heard(&mut self, step: u32, turn: u32, news: News) -> Vec<Todo> {
        let Some(n) = self.at(step).filter(|n| self.stages[*n].turn == turn) else { return vec![] };
        let lasts = self.what(n).lasts();
        // Nobody knows how long a server needs until it answers. As long as it is there, it may still do so.
        let slow = (0..n).any(|m| self.what(m).lasts() && (self.stages[m].program.is_some() || self.stages[m].state == State::Starting));
        if slow && matches!(news, News::Failed(Why::NoAnswer(_))) && self.stages[n].state == State::Starting {
            let todo = self.start(n);
            self.stages[n].late = true;
            return vec![todo];
        }
        let s = &mut self.stages[n];
        let starting = s.state == State::Starting;
        match news {
            News::Started(p) => {
                s.program = Some(p);
                // Somebody was faster with the button than Windows with the program.
                return if s.state == State::Stopping { vec![Todo::Interrupt(step)] } else { vec![] };
            }
            News::Ready if starting => s.state = if lasts { State::Running } else { State::Done },
            News::Opened(w) => {
                s.window = Some(w);
                if starting {
                    s.state = State::Done;
                }
            }
            News::Sent if starting => s.state = State::Sent,
            News::Ended(code) => {
                s.ended = Some(code);
                if starting && !lasts {
                    s.state = if code == 0 { State::Done } else { State::Failed(Why::Ended(Some(code))) };
                }
            }
            News::Gone => {
                (s.program, s.resists) = (None, false);
                if s.again {
                    return vec![self.start(n)];
                }
                if s.state == State::Stopping {
                    s.state = State::Stopped;
                } else if starting && !lasts {
                    // It ended while we were away, so nobody knows how.
                    s.state = State::Failed(Why::Ended(s.ended));
                } else if lasts && matches!(s.state, State::Starting | State::Running) {
                    s.state = State::Failed(Why::Ended(s.ended));
                    // Nobody will answer there any more, so there is no point in waiting for the whole minute.
                    return self.wait_no_more(n);
                }
            }
            News::Failed(why) => match s.state {
                State::Stopping => s.state = State::Stopped,
                State::Starting => s.state = State::Failed(why),
                _ => {}
            },
            News::Resists => s.resists = s.program.is_some() && s.state == State::Stopping,
            News::Closed => (s.window, s.closing) = (None, false),
            _ => {}
        }
        self.go_on()
    }
    /// The waiting for a port behind a server that is gone starts over when that is back.
    fn wait_no_more(&mut self, server: usize) -> Vec<Todo> {
        let mut out = vec![];
        for n in server + 1..self.stages.len() {
            if matches!(self.what(n), What::Port { .. }) && self.stages[n].state == State::Starting {
                self.stages[n].state = State::Waiting;
                out.push(self.give_up(n));
            }
        }
        out
    }
    /// Whatever is still heard about this turn no longer counts.
    fn give_up(&mut self, n: usize) -> Todo {
        self.stages[n].turn += 1;
        Todo::Cancel(self.workspace.steps[n].id)
    }

    pub fn asked(&mut self, wish: Wish) -> Vec<Todo> {
        match wish {
            Wish::Stop => self.stop(),
            Wish::Close => {
                let mut out = vec![];
                for n in (0..self.stages.len()).rev() {
                    let s = &mut self.stages[n];
                    if s.window.is_some() {
                        s.closing = true;
                        out.push(Todo::Close(self.workspace.steps[n].id));
                    }
                }
                out.extend(self.stop());
                out
            }
            Wish::Force => {
                let mut out = self.stop();
                out.retain(|t| matches!(t, Todo::Cancel(_)));
                for n in (0..self.stages.len()).rev().filter(|n| self.stages[*n].program.is_some()) {
                    out.push(Todo::Force(self.workspace.steps[n].id));
                }
                out
            }
            Wish::StopOne(step) => self.at(step).and_then(|n| self.end(n)).into_iter().collect(),
            Wish::Again(step) => {
                let Some(n) = self.at(step) else { return vec![] };
                let s = &mut self.stages[n];
                if s.program.is_some() {
                    s.again = true;
                    s.state = State::Stopping;
                    return vec![Todo::Interrupt(step)];
                }
                // While it is on its way already, or still to come, there is nothing to repeat.
                if matches!(s.state, State::Starting | State::Waiting | State::Stopping) {
                    return vec![];
                }
                self.stopped = false;
                let mut out = vec![self.start(n)];
                if !self.workspace.steps[n].waits {
                    out.extend(self.go_on());
                }
                out
            }
            Wish::Skip(step) => {
                let Some(n) = self.at(step).filter(|n| self.can_skip(*n)) else { return vec![] };
                let mut out = vec![];
                if self.stages[n].state == State::Starting {
                    out.push(self.give_up(n));
                }
                self.stages[n].state = State::Skipped;
                out.extend(self.go_on());
                out
            }
        }
    }
    /// Only while others wait for what is behind it. A command that runs has to be stopped first.
    fn can_skip(&self, n: usize) -> bool {
        let s = &self.stages[n];
        let open = matches!(s.state, State::Failed(_) | State::Stopped) || s.state == State::Starting && !matches!(self.what(n), What::Run { .. });
        !self.stopped && open && s.program.is_none() && self.stages[n..].iter().any(|s| s.state == State::Waiting)
    }
    pub fn skippable(&self, step: u32) -> bool {
        self.at(step).is_some_and(|n| self.can_skip(n))
    }
    fn stop(&mut self) -> Vec<Todo> {
        self.stopped = true;
        (0..self.stages.len()).rev().filter_map(|n| self.end(n)).collect()
    }
    fn end(&mut self, n: usize) -> Option<Todo> {
        let run = matches!(self.what(n), What::Run { .. });
        let s = &mut self.stages[n];
        s.again = false;
        if s.program.is_some() {
            // Asking twice in a row would be a second Ctrl+C, at which many programs leave without tidying up.
            let asked = s.state == State::Stopping && !std::mem::take(&mut s.resists);
            s.state = State::Stopping;
            return (!asked).then_some(Todo::Interrupt(self.workspace.steps[n].id));
        }
        match s.state {
            State::Waiting => s.state = State::Stopped,
            State::Starting if run => s.state = State::Stopping,
            State::Starting => {
                s.state = State::Stopped;
                return Some(self.give_up(n));
            }
            _ => {}
        }
        None
    }

    /// The ports where nobody should answer yet when this server starts: those waited for behind it. Only for the first server and
    /// the first try. Another one of the workspace may have opened them, and whoever tries again knows what there was to know.
    pub fn free_ports(&self, step: u32) -> Vec<u16> {
        let Some(n) = self.at(step).filter(|n| self.what(*n).lasts() && self.stages[*n].turn == 1) else { return vec![] };
        if self.stages.iter().any(|s| s.program.is_some()) {
            return vec![];
        }
        self.workspace.steps[n..].iter().filter_map(|s| if let What::Port { port, .. } = s.what { Some(port) } else { None }).collect()
    }
    /// Something is on its way, so there will be news.
    pub fn starting(&self) -> bool {
        self.stages.iter().any(|s| s.state == State::Starting)
    }
    /// Programs of it are running, or about to.
    pub fn alive(&self) -> bool {
        self.stages.iter().any(|s| s.program.is_some() || matches!(s.state, State::Starting | State::Stopping))
    }
    /// Nothing of it is left, neither programs nor windows.
    pub fn over(&self) -> bool {
        !self.alive() && self.stages.iter().all(|s| s.window.is_none())
    }
    pub fn resists(&self) -> bool {
        self.stages.iter().any(|s| s.resists)
    }
    /// The first step that went wrong.
    pub fn failed(&self) -> Option<(u32, &Why)> {
        let mut all = self.workspace.steps.iter().zip(&self.stages);
        all.find_map(|(s, g)| if let State::Failed(w) = &g.state { Some((s.id, w)) } else { None })
    }
    /// How many steps are through, of how many.
    pub fn through(&self) -> (usize, usize) {
        let done = |s: &&Stage| matches!(s.state, State::Running | State::Done | State::Sent | State::Skipped);
        (self.stages.iter().filter(done).count(), self.stages.len())
    }

    /// After a restart of ours: what of it is still there. `None` if nothing is. What had not been started by then is not started now.
    pub fn found_again(mut self, program: impl Fn(Program) -> bool, window: impl Fn(Window) -> bool) -> Option<Live> {
        let same = self.stages.len() == self.workspace.steps.len();
        for s in &mut self.stages {
            s.program = s.program.filter(|p| program(*p));
            s.window = s.window.filter(|w| window(*w));
            (s.resists, s.closing, s.again) = (false, false, false);
        }
        for n in 0..self.stages.len().min(self.workspace.steps.len()) {
            let lasts = self.what(n).lasts();
            let s = &mut self.stages[n];
            let there = s.program.is_some();
            s.state = match std::mem::replace(&mut s.state, State::Waiting) {
                // Nobody waits for its end any more. It goes on like before.
                State::Starting | State::Running | State::Stopping if there && lasts => State::Running,
                State::Starting if there => State::Starting,
                State::Stopping if there => State::Done,
                State::Running => State::Failed(Why::Ended(None)),
                State::Starting | State::Stopping | State::Waiting => State::Stopped,
                other => other,
            };
        }
        (same && !self.over()).then_some(self)
    }
}

/// What a program has written, as a terminal would leave it standing: without colours and moves of the cursor, and of a line that was
/// written over and over, as for the progress of something, only the last state.
pub fn written(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut line, mut over) = (out.len(), false);
    let mut all = text.chars().peekable();
    while let Some(c) = all.next() {
        match c {
            '\u{1b}' => match all.next() {
                Some('[') => drop(all.by_ref().find(|c| ('@'..='~').contains(c))),
                // A title or a link, up to its end.
                Some(']') => {
                    while let Some(c) = all.next() {
                        if c == '\u{7}' || c == '\u{1b}' && all.next_if_eq(&'\\').is_some() {
                            break;
                        }
                    }
                }
                Some('(' | ')') => drop(all.next()),
                _ => {}
            },
            '\r' => over = true,
            '\n' => {
                out.push('\n');
                (line, over) = (out.len(), false);
            }
            '\u{8}' => {
                if out.len() > line {
                    out.pop();
                }
            }
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => {
                if std::mem::take(&mut over) {
                    out.truncate(line);
                }
                out.push(c);
            }
        }
    }
    out
}
/// The last lines with something in them.
pub fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.trim_end().lines().map(str::trim_end).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::{Shell, Step};
    use crate::workspaces::Place;
    use State::*;

    fn run(lasts: bool) -> What {
        What::Run { line: "x".into(), shell: Shell::PowerShell, shown: false, lasts }
    }
    fn app(target: &str) -> What {
        What::App { target: target.into(), args: vec![] }
    }
    fn pages(browser: Option<&str>) -> What {
        What::Pages { browser: browser.map(String::from), urls: vec!["localhost:8000".into()] }
    }
    const PORT: What = What::Port { port: 8000, within: 60 };
    fn of(all: Vec<What>) -> Workspace {
        let steps = all.into_iter().zip(1..).map(|(w, id)| Step { id, ..Step::new(w) }).collect();
        Workspace { name: "Shop".into(), steps, ..Default::default() }
    }
    /// The editor, two servers, the port and two windows of the browser: what it is all about.
    fn shop() -> (Live, Vec<Todo>) {
        Live::begin(of(vec![app("code"), run(true), run(true), PORT, pages(Some("chrome")), pages(Some("chrome"))]))
    }
    fn p(pid: u32) -> Program {
        Program { pid, since: 100 }
    }
    fn w(hwnd: i64) -> Window {
        Window { hwnd, of: p(900) }
    }
    fn states(l: &Live) -> Vec<State> {
        l.stages.iter().map(|s| s.state.clone()).collect()
    }
    /// Everything up to the port.
    fn waiting() -> Live {
        let (mut l, todo) = shop();
        assert_eq!(todo, [Todo::Start(1, 1), Todo::Start(2, 1)], "the window of the editor holds nobody up");
        assert!(l.heard(2, 1, News::Started(p(20))).is_empty());
        assert!(l.heard(1, 1, News::Opened(w(10))).is_empty());
        assert_eq!(l.heard(2, 1, News::Ready), [Todo::Start(3, 1)]);
        assert!(l.heard(3, 1, News::Started(p(30))).is_empty());
        assert_eq!(l.heard(3, 1, News::Ready), [Todo::Start(4, 1)]);
        l
    }
    fn up() -> Live {
        let mut l = waiting();
        assert_eq!(l.heard(4, 1, News::Ready), [Todo::Start(5, 1)], "only one waits for a window of the same app");
        assert_eq!(l.heard(5, 1, News::Opened(w(50))), [Todo::Start(6, 1)]);
        assert!(l.heard(6, 1, News::Sent).is_empty());
        l
    }

    #[test]
    fn everything_goes_well() {
        let l = up();
        assert_eq!(states(&l), [Done, Running, Running, Done, Done, Sent]);
        assert!(!l.starting() && l.alive() && !l.over() && l.failed().is_none());
        assert_eq!(l.through(), (6, 6));
    }
    #[test]
    fn whatever_fails_stops_what_follows_and_nothing_else() {
        for at in 0..5u32 {
            let (mut l, _) = Live::begin(of(vec![run(true), run(true), run(true), run(true), run(true)]));
            for id in 1..=at {
                l.heard(id, 1, News::Started(p(id)));
                assert_eq!(l.heard(id, 1, News::Ready), [Todo::Start(id + 1, 1)]);
            }
            let why = Why::NotStarted("no".into());
            assert!(l.heard(at + 1, 1, News::Failed(why.clone())).is_empty());
            let mut expected = vec![Running; at as usize];
            expected.push(Failed(why.clone()));
            expected.resize(5, Waiting);
            assert_eq!(states(&l), expected);
            assert_eq!(l.failed(), Some((at + 1, &why)));
            assert!(!l.starting() && l.alive() == (at > 0));
        }
    }
    #[test]
    fn a_step_that_failed_can_be_tried_again_or_left_out() {
        let first = || {
            let mut l = waiting();
            assert!(l.heard(4, 1, News::Failed(Why::Taken(8000, String::new()))).is_empty());
            l
        };
        let mut l = first();
        assert_eq!(l.asked(Wish::Again(4)), [Todo::Start(4, 2)]);
        assert!(l.asked(Wish::Again(4)).is_empty(), "two clicks are not two tries");
        assert!(l.heard(4, 1, News::Ready).is_empty(), "that was about the first time");
        assert_eq!(l.heard(4, 2, News::Ready), [Todo::Start(5, 1)]);
        let mut l = first();
        assert!(l.skippable(4) && !l.skippable(2));
        assert_eq!(l.asked(Wish::Skip(4)), [Todo::Start(5, 1)]);
        assert_eq!(l.stages[3].state, Skipped);
        assert!(l.asked(Wish::Skip(4)).is_empty() && l.asked(Wish::Skip(99)).is_empty());
    }
    #[test]
    fn nobody_has_to_wait_for_a_port_to_the_end() {
        let mut l = waiting();
        assert_eq!(l.asked(Wish::Skip(4)), [Todo::Cancel(4), Todo::Start(5, 1)]);
        assert!(l.heard(4, 1, News::Failed(Why::NoAnswer(8000))).is_empty());
        assert_eq!(l.stages[3].state, Skipped);
    }
    #[test]
    fn a_slow_server_gets_all_the_time_it_needs() {
        let mut l = waiting();
        for turn in 1..5 {
            assert_eq!(l.heard(4, turn, News::Failed(Why::NoAnswer(8000))), [Todo::Start(4, turn + 1)]);
            assert!(l.starting() && l.stages[3].late && l.failed().is_none() && l.skippable(4));
        }
        assert_eq!(l.heard(4, 5, News::Ready), [Todo::Start(5, 1)]);
        // Once no server is left, nobody will answer.
        let mut l = waiting();
        l.heard(4, 1, News::Failed(Why::NoAnswer(8000)));
        assert_eq!(l.heard(2, 1, News::Gone), [Todo::Cancel(4)]);
        let (mut l, _) = Live::begin(of(vec![PORT, pages(None)]));
        assert!(l.heard(1, 1, News::Failed(Why::NoAnswer(8000))).is_empty());
        assert_eq!(states(&l), [Failed(Why::NoAnswer(8000)), Waiting]);
    }
    #[test]
    fn a_server_that_dies_ends_the_waiting_for_its_port_at_once() {
        let mut l = waiting();
        assert!(l.heard(2, 1, News::Ended(3)).is_empty(), "what it has started may still be there");
        assert_eq!(l.stages[1].state, Running);
        assert_eq!(l.heard(2, 1, News::Gone), [Todo::Cancel(4)]);
        assert_eq!(states(&l), [Done, Failed(Why::Ended(Some(3))), Running, Waiting, Waiting, Waiting]);
        // Back again, it goes on from there, and the other server was never touched.
        assert_eq!(l.asked(Wish::Again(2)), [Todo::Start(2, 2)]);
        l.heard(2, 2, News::Started(p(21)));
        let todo = l.heard(2, 2, News::Ready);
        assert!(matches!(todo[..], [Todo::Start(4, turn)] if turn > 1));
        assert_eq!(l.stages[2].program, Some(p(30)));
    }
    #[test]
    fn a_server_that_dies_later_is_only_told() {
        let mut l = up();
        l.heard(3, 1, News::Ended(0));
        assert!(l.heard(3, 1, News::Gone).is_empty());
        assert_eq!(states(&l), [Done, Running, Failed(Why::Ended(Some(0))), Done, Done, Sent], "a server is not meant to end, whatever it says");
        assert_eq!(l.stages[2].turn, 1, "nothing starts again by itself");
    }
    #[test]
    fn a_server_that_is_done_at_once_has_failed() {
        let (mut l, _) = Live::begin(of(vec![run(true), run(false)]));
        l.heard(1, 1, News::Started(p(1)));
        l.heard(1, 1, News::Ended(0));
        assert!(l.heard(1, 1, News::Gone).is_empty());
        assert_eq!(states(&l), [Failed(Why::Ended(Some(0))), Waiting]);
    }
    #[test]
    fn a_command_is_judged_by_its_end() {
        for (code, state, next) in [(0, Done, vec![Todo::Start(2, 1)]), (1, Failed(Why::Ended(Some(1))), vec![])] {
            let (mut l, _) = Live::begin(of(vec![run(false), run(true)]));
            l.heard(1, 1, News::Started(p(1)));
            assert_eq!(l.heard(1, 1, News::Ended(code)), next);
            assert_eq!(l.stages[0].state, state);
            // It may have left something running that belongs to it, as `docker compose up -d` does.
            assert!(l.stages[0].program.is_some());
            l.heard(1, 1, News::Gone);
            assert_eq!((l.stages[0].state.clone(), l.stages[0].program), (state, None));
        }
    }
    #[test]
    fn stopping_ends_the_servers_and_touches_no_window() {
        let mut l = up();
        assert_eq!(l.asked(Wish::Stop), [Todo::Interrupt(3), Todo::Interrupt(2)], "the last one first");
        assert!(l.asked(Wish::Stop).is_empty(), "a second time would be a second Ctrl+C");
        assert!(l.heard(2, 1, News::Ended(1)).is_empty() && l.heard(2, 1, News::Gone).is_empty());
        l.heard(3, 1, News::Gone);
        assert_eq!(states(&l), [Done, Stopped, Stopped, Done, Done, Sent]);
        assert!(!l.alive() && !l.over() && l.stages[0].window.is_some());
    }
    #[test]
    fn stopping_halfway_starts_nothing_more() {
        let mut l = waiting();
        assert_eq!(l.asked(Wish::Stop), [Todo::Cancel(4), Todo::Interrupt(3), Todo::Interrupt(2)]);
        assert!(l.heard(4, 1, News::Ready).is_empty(), "the port answers after all, and nobody cares");
        assert_eq!(states(&l), [Done, Stopping, Stopping, Stopped, Stopped, Stopped]);
        // Before Windows has even said that it started.
        let (mut l, _) = Live::begin(of(vec![run(true), run(true)]));
        assert!(l.asked(Wish::Stop).is_empty() && l.alive());
        assert_eq!(l.heard(1, 1, News::Started(p(1))), [Todo::Interrupt(1)]);
        assert!(l.heard(1, 1, News::Ready).is_empty());
        assert!(l.heard(1, 1, News::Gone).is_empty());
        assert!(states(&l) == [Stopped, Stopped] && l.over());
        let (mut l, _) = Live::begin(of(vec![run(true)]));
        l.asked(Wish::Stop);
        l.heard(1, 1, News::Failed(Why::NotStarted("no".into())));
        assert!(states(&l) == [Stopped] && l.over());
    }
    #[test]
    fn closing_takes_the_windows_first_and_only_those_that_are_known() {
        let mut l = up();
        assert_eq!(l.asked(Wish::Close), [Todo::Close(5), Todo::Close(1), Todo::Interrupt(3), Todo::Interrupt(2)]);
        assert!(l.stages[0].closing && !l.stages[5].closing);
        [2, 3].into_iter().for_each(|s| drop(l.heard(s, 1, News::Gone)));
        l.heard(5, 1, News::Closed);
        assert!(!l.over(), "the editor asks whether to save");
        l.heard(1, 1, News::Closed);
        assert!(l.over());
    }
    #[test]
    fn force_is_for_programs_only() {
        let mut l = up();
        l.asked(Wish::Close);
        l.heard(2, 1, News::Gone);
        l.heard(3, 1, News::Resists);
        assert!(l.resists());
        assert_eq!(l.asked(Wish::Force), [Todo::Force(3)], "no window, and nothing that is gone");
        l.heard(3, 1, News::Gone);
        assert!(!l.resists() && !l.alive());
        assert!(up().heard(2, 1, News::Resists).is_empty() && !up().resists(), "nobody has asked it to end");
        let mut l = waiting();
        assert_eq!(l.asked(Wish::Force), [Todo::Cancel(4), Todo::Force(3), Todo::Force(2)]);
    }
    #[test]
    fn whoever_resists_can_be_asked_once_more() {
        let mut l = up();
        assert_eq!(l.asked(Wish::StopOne(2)), [Todo::Interrupt(2)]);
        assert!(l.asked(Wish::StopOne(2)).is_empty());
        l.heard(2, 1, News::Resists);
        assert_eq!(l.asked(Wish::StopOne(2)), [Todo::Interrupt(2)]);
        assert!(!l.resists() && l.stages[2].state == Running);
    }
    #[test]
    fn a_server_starts_again_only_after_it_has_ended() {
        let mut l = up();
        assert_eq!(l.asked(Wish::Again(2)), [Todo::Interrupt(2)]);
        l.heard(2, 1, News::Ended(1));
        assert_eq!(l.heard(2, 1, News::Gone), [Todo::Start(2, 2)]);
        l.heard(2, 2, News::Started(p(22)));
        assert!(l.heard(2, 2, News::Ready).is_empty());
        assert_eq!(states(&l), [Done, Running, Running, Done, Done, Sent], "and nothing else does");
        // Unless somebody has changed their mind.
        l.asked(Wish::Again(2));
        l.asked(Wish::Stop);
        assert!(l.heard(2, 2, News::Gone).is_empty());
        assert_eq!(l.stages[1].state, Stopped);
        // One server of a workspace that was stopped can come back alone.
        l.heard(3, 1, News::Gone);
        assert_eq!(l.asked(Wish::Again(3)), [Todo::Start(3, 2)]);
        assert!(l.heard(3, 2, News::Ready).is_empty());
    }
    #[test]
    fn another_server_on_the_port_is_noticed_before_ours_starts() {
        let (l, _) = shop();
        assert_eq!((l.free_ports(2), l.free_ports(1), l.free_ports(99)), (vec![8000], vec![], vec![]));
        let l = waiting();
        assert!(l.free_ports(3).is_empty(), "the first one may have opened it");
        let (mut l, _) = Live::begin(of(vec![PORT, run(true)]));
        l.heard(1, 1, News::Ready);
        assert!(l.free_ports(2).is_empty(), "a database that has to be there before");
        let (mut l, _) = Live::begin(of(vec![run(true), PORT]));
        l.heard(1, 1, News::Failed(Why::Taken(8000, "python".into())));
        l.asked(Wish::Again(1));
        assert!(l.free_ports(1).is_empty(), "it was said, and somebody wants it all the same");
    }
    #[test]
    fn windows_go_to_their_places_once_everything_is_there() {
        let place = Place { app: "code".into(), screen: "a".into(), at: [0.0, 0.0, 1.0, 1.0], maximized: false, minimized: false };
        let all = |steps| Workspace { windows: vec![place.clone()], ..of(steps) };
        let (mut l, todo) = Live::begin(all(vec![app("code"), run(true)]));
        assert_eq!(todo.len(), 2);
        l.heard(2, 1, News::Started(p(1)));
        assert!(l.heard(2, 1, News::Ready).is_empty(), "the editor is not there yet");
        assert_eq!(l.heard(1, 1, News::Opened(w(1))), [Todo::Arrange]);
        l.asked(Wish::Again(2));
        l.heard(2, 1, News::Gone);
        assert!(l.heard(2, 2, News::Ready).is_empty(), "only once: somebody may have moved them since");
        assert_eq!(Live::begin(all(vec![])).1, [Todo::Arrange]);
    }
    #[test]
    fn apps_with_different_windows_need_not_wait_for_each_other() {
        let (_, todo) = Live::begin(of(vec![app(r"C:\x\Code.exe"), pages(Some("chrome")), pages(None), app("code")]));
        assert_eq!(todo, [Todo::Start(1, 1), Todo::Start(2, 1), Todo::Start(3, 1)]);
    }
    #[test]
    fn after_a_restart_only_what_is_there_still_counts() {
        let again = |l: &Live, program: fn(Program) -> bool| {
            let text = serde_json::to_string(l).unwrap();
            serde_json::from_str::<Live>(&text).unwrap().found_again(program, |w| w.hwnd == 10)
        };
        let l = again(&up(), |x| x == p(20)).unwrap();
        assert_eq!(states(&l), [Done, Running, Failed(Why::Ended(None)), Done, Done, Sent]);
        assert!(l.stages[0].window.is_some() && l.stages[4].window.is_none());
        // The same number, but started at another time.
        let l = again(&up(), |x| x == Program { since: 101, ..p(20) }).unwrap();
        assert!(l.stages.iter().all(|s| s.program.is_none()));
        // In the middle of it: nothing goes on by itself.
        let mut l = again(&waiting(), |_| true).unwrap();
        assert_eq!(states(&l), [Done, Running, Running, Stopped, Stopped, Stopped]);
        assert!(!l.starting() && l.heard(4, 1, News::Ready).is_empty());
        let turn = l.stages[1].turn;
        assert!(l.heard(2, turn, News::Gone).is_empty());
        let mut l = waiting();
        l.stages[0].window = None;
        assert!(again(&l, |_| false).is_none());
        // Asked to end when we went away ourselves.
        let mut l = up();
        l.asked(Wish::Stop);
        assert_eq!(states(&again(&l, |_| true).unwrap())[1..3], [Running, Running]);
    }
    #[test]
    fn a_command_that_ended_while_we_were_away_has_not_gone_well() {
        let (mut l, _) = Live::begin(of(vec![run(false), run(true)]));
        l.heard(1, 1, News::Started(p(1)));
        let mut l = l.found_again(|_| true, |_| true).unwrap();
        assert!(l.heard(1, 1, News::Gone).is_empty());
        assert_eq!(states(&l), [Failed(Why::Ended(None)), Stopped]);
    }
    #[test]
    fn a_damaged_note_of_what_runs_does_no_harm() {
        let mut l = up();
        l.stages.pop();
        assert!(l.clone().found_again(|_| true, |_| true).is_none());
        assert!(l.heard(6, 1, News::Ready).is_empty());
    }
    #[test]
    fn what_a_program_writes_is_read_without_its_colours() {
        assert_eq!(written("\u{1b}[32mok\u{1b}[0m\r\nnext\u{1b}]0;title\u{7}!\r\n"), "ok\nnext!\n");
        assert_eq!(written("10%\r50%\r100%\ndone"), "100%\ndone");
        assert_eq!(written("ab\u{8}c\td\u{0}\u{1b}"), "ac    d");
        assert_eq!(written("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{1b}\\"), "link");
        assert_eq!(last_lines("a\nb\n\nc\n\n", 2), "\nc");
        assert_eq!(last_lines("", 5), "");
    }
}
