//! A workspace out of what is open: the list of what was found, what of it is ticked, and what was made of it by hand. All of it is only
//! in memory until somebody presses Save, and an AI hears of it only after a click that is there for nothing else.
use crate::ai::Unasked;
use crate::app::App;
use crate::edits::Part;
use crate::jobs::Msg;
use crate::runs::sum;
use crate::state::*;
use crate::surface::Page as Sheet;
use crate::views::topic;
use smooth_core::ai::{Ask, Event, Fault, Part as Piece, Turn, Who, Why};
use smooth_core::clone::{build, choose, found, sort, Choice, Found, Item, Known, Window};
use smooth_core::edit::TextBox;
use smooth_core::edits::{texts, with, Kind};
use smooth_core::i18n::tr;
use smooth_core::search::plain;
use smooth_core::steps::{Shell, Step, What as Does};
use smooth_core::workspaces::{Workspace, Workspaces};
use smooth_platform::{clone as look, util};
use std::sync::atomic::{AtomicU64, Ordering};

/// What can be done there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// From the list of workspaces, with the name that was typed there.
    Begin,
    /// Look again, for the same apps or for all.
    Again,
    All,
    Tick(u32),
    Open(u32),
    /// From one of them, or from what an AI gets to read, to the list.
    Back,
    Shell(Shell),
    Shown(bool),
    /// Choose a folder or a program for that field.
    Pick(Part),
    /// Show what an AI gets to read.
    Reads,
    /// Let it sort them, no longer wait for it, and have them as they were before.
    Sort,
    Stop,
    Unsorted,
    Save,
    Cancel,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloning {
    pub turn: u64,
    /// Which apps were asked for, and the words that fit none of them.
    pub typed: String,
    pub missing: Vec<String>,
    pub looking: bool,
    pub items: Vec<Item>,
    /// Private windows, and programs that run as administrator. Nothing else is known of them.
    pub private: usize,
    pub raised: usize,
    /// The one whose fields are there, by its number.
    pub open: Option<(u32, Step)>,
    /// What an AI gets to read is shown.
    pub reads: bool,
    /// The number of the question, while it is being answered.
    pub sorting: Option<u64>,
    pub answer: String,
    /// Before an AI has sorted them.
    pub before: Option<Vec<Item>>,
    pub failed: String,
    /// All of it has been on the screen.
    pub read: bool,
    /// Another order is another page, which begins at its top.
    pub page: u32,
}
impl Cloning {
    /// What an AI has said is over. Whatever is wrong with it, the list stays as it is.
    fn sorted(&mut self, why: &Why) -> Option<String> {
        self.sorting = None;
        let answer = std::mem::take(&mut self.answer);
        self.failed = match why {
            Why::Failed(f) => [f.fault.text(), &f.said].join(" ").trim().into(),
            Why::Refused => tr("The service does not answer this").into(),
            Why::Long => tr("The model had no room for the rest").into(),
            Why::Done | Why::Calls | Why::Cut => match sort::read(&answer, &self.items) {
                Some(s) => {
                    self.before = Some(self.items.clone());
                    sort::apply(&mut self.items, &s);
                    (self.read, self.page) = (false, self.page + 1);
                    self.failed.clear();
                    return Some(s.name);
                }
                None => tr("The answer could not be used. Nothing was changed").into(),
            },
        };
        None
    }
}

impl State {
    /// The one that is open, with everything that is in the fields by now.
    pub fn cloned_step(&self) -> Option<Step> {
        let (_, s) = self.cloning.as_ref()?.open.as_ref()?;
        let text = |p| self.draft(Field::Clone(p));
        let what = with(&s.what, [text(Part::Main), text(Part::More)]);
        let folder = if Kind::of(&what).is_some_and(Kind::has_folder) { Some(text(Part::StepFolder).trim().to_string()).filter(|f| !f.is_empty()) } else { s.folder.clone() };
        Some(Step { name: text(Part::StepName).trim().into(), what, folder, ..s.clone() })
    }
    /// The workspace that has the name in the field already, also if only capitals or accents differ and no other one is meant. What is
    /// ticked comes to what it has.
    pub fn clones_into(&self) -> Option<&Workspace> {
        let name = Workspaces::named(self.draft(Field::Clone(Part::Name)));
        let mut like = self.workspaces.iter().filter(|w| plain(&w.name) == plain(&name));
        self.workspaces.get(&name).or_else(|| like.next().filter(|_| like.next().is_none()))
    }
}

impl App {
    /// The page with everything that is open now. `name`: what the workspace is to be called, which may be one there is; `apps`: what
    /// somebody has typed to have only some of them. Both can be empty. Nothing is kept or sent by this.
    pub fn clone_workspace(&mut self, name: &str, apps: &str) {
        static TURN: AtomicU64 = AtomicU64::new(1);
        self.end_clone();
        let mut windows = self.windows_to_clone();
        let known: Vec<Known> = windows.iter().map(|w| Known::of(&w.1)).collect();
        let Choice { ids, unknown } = choose(apps, &known);
        if !(ids.is_empty() && unknown.is_empty()) {
            windows.retain(|w| ids.contains(&w.1.app));
        }
        let turn = TURN.fetch_add(1, Ordering::Relaxed);
        self.st.cloning = Some(Cloning { turn, typed: apps.trim().into(), missing: unknown, looking: true, ..Default::default() });
        self.st.drafts.insert(Field::Clone(Part::Name), TextBox::new(name.trim()));
        self.open(What::Clone, None, None);
        self.dirty |= topic::EDIT | topic::VIEW;
        let link = self.link.clone();
        util::thread("clone", move || {
            let all = windows.len();
            let raw = look::look(windows);
            let found = found(&raw, &look::there);
            link.send(Msg::Cloned(turn, Box::new(found), all - raw.windows.len()));
        });
    }
    /// With all that is known of them without asking anybody.
    fn windows_to_clone(&self) -> Vec<(isize, Window)> {
        let st = &self.st;
        let of = |(h, app, pid): (isize, String, u32)| {
            let w = st.wins.iter().find(|w| w.hwnd == h)?;
            let target = if st.app(&app).is_some() { app.clone() } else { w.exe.clone() };
            let place = self.place_of(h, &app);
            Some((h, Window { name: st.app_name(&app), app, target, exe: w.exe.clone(), aumid: w.aumid.clone(), title: w.title.clone(), pid, place, ..Default::default() }))
        };
        self.on_this_desktop().into_iter().filter_map(of).collect()
    }
    pub fn cloned(&mut self, turn: u64, f: Found, raised: usize) {
        let Some(c) = self.st.cloning.as_mut().filter(|c| c.turn == turn) else { return };
        (c.looking, c.items, c.private, c.raised) = (false, f.items, f.private, raised);
        self.dirty |= topic::EDIT | topic::VIEW;
    }
    /// Nobody waits for it any more, and nothing of it stays.
    pub fn end_clone(&mut self) {
        if self.st.cloning.is_none() {
            return;
        }
        self.stop_sorting();
        self.st.cloning = None;
        self.st.drafts.retain(|f, _| !matches!(f, Field::Clone(_)));
    }
    fn stop_sorting(&mut self) {
        if let Some(turn) = self.st.cloning.as_mut().and_then(|c| c.sorting.take()) {
            self.stop_ai(turn);
        }
    }

    pub fn do_clone(&mut self, d: Do) {
        self.dirty |= topic::EDIT | topic::VIEW;
        let name = self.st.draft(Field::Clone(Part::Name)).to_string();
        match d {
            Do::Begin => {
                let name = if self.st.renames.is_none() { self.st.draft(Field::Workspace).to_string() } else { String::new() };
                return self.clone_workspace(&name, "");
            }
            Do::Again => {
                let typed = self.st.cloning.as_ref().map(|c| c.typed.clone()).unwrap_or_default();
                return self.clone_workspace(&name, &typed);
            }
            Do::All => return self.clone_workspace(&name, ""),
            Do::Cancel => {
                self.end_clone();
                return self.open(What::Workspaces, None, None);
            }
            Do::Save => return self.save_clone(),
            Do::Sort => return self.sort_clone(),
            Do::Stop => return self.stop_sorting(),
            Do::Pick(part) => return self.pick(part),
            _ => {}
        }
        // While an AI sorts them, they stay as it has read them.
        let step = self.st.cloned_step();
        let Some(c) = self.st.cloning.as_mut().filter(|c| c.sorting.is_none()) else { return };
        match d {
            Do::Tick(n) => c.items.iter_mut().filter(|i| i.step.id == n).for_each(|i| i.on = !i.on),
            Do::Open(n) => {
                let Some(s) = c.items.iter().find(|i| i.step.id == n).map(|i| i.step.clone()) else { return };
                c.open = Some((n, s.clone()));
                let [main, more] = texts(&s.what);
                self.set_field(None);
                for (p, t) in [(Part::Main, main), (Part::More, more), (Part::StepName, s.name), (Part::StepFolder, s.folder.unwrap_or_default())] {
                    self.st.drafts.insert(Field::Clone(p), TextBox::new(&t));
                }
                self.show_focus(None);
            }
            Do::Back => {
                c.reads = false;
                if let Some(((n, was), now)) = c.open.take().zip(step) {
                    if let Some(i) = c.items.iter_mut().find(|i| i.step.id == n && was.id == n) {
                        let before = i.step.clone();
                        i.corrected(now);
                        // It would bring back what was there before that, too.
                        c.before.take_if(|_| i.step != before);
                    }
                }
                self.set_field(None);
            }
            Do::Shell(to) => {
                if let Some((_, Step { what: Does::Run { shell, .. }, .. })) = &mut c.open {
                    *shell = to;
                }
            }
            Do::Shown(on) => {
                if let Some((_, Step { what: Does::Run { shown, .. }, .. })) = &mut c.open {
                    *shown = on;
                }
            }
            Do::Reads => c.reads = true,
            Do::Unsorted => {
                if let Some(was) = c.before.take() {
                    (c.items, c.page) = (was, c.page + 1);
                }
            }
            _ => {}
        }
    }
    pub fn clone_picked(&mut self, part: Part, path: String) {
        // Another one may be open by now.
        let app = self.st.cloning.as_ref().and_then(|c| c.open.as_ref()).is_some_and(|o| part != Part::Main || matches!(o.1.what, Does::App { .. }));
        if app {
            self.st.drafts.insert(Field::Clone(part), TextBox::new(&path));
            self.dirty |= topic::EDIT | topic::VIEW;
        }
    }

    fn sort_clone(&mut self) {
        let Some(c) = self.st.cloning.as_ref().filter(|c| c.sorting.is_none() && c.items.iter().any(|i| i.on)) else { return };
        let text = sort::text(&c.items);
        let ask = move || Ask { system: sort::ROLE.into(), turns: vec![Turn { who: Who::User, parts: vec![Piece::Text(text)] }], tools: vec![] };
        let asked = self.ask_ai(ask);
        let Some(c) = &mut self.st.cloning else { return };
        c.failed.clear();
        c.answer.clear();
        match asked {
            Ok(turn) => c.sorting = Some(turn),
            Err(Unasked::NotReady) => c.failed = Fault::Key.text().into(),
            Err(Unasked::NoModel) => c.failed = Fault::Unknown.text().into(),
            Err(Unasked::Busy) => c.failed = tr("The AI is still answering something else").into(),
        }
    }
    /// Whether this was an answer for here.
    pub fn clone_hears(&mut self, turn: u64, e: &Event) -> bool {
        let Some(c) = self.st.cloning.as_mut().filter(|c| c.sorting == Some(turn)) else { return false };
        match e {
            // Far more than a list of names needs.
            Event::Text(t) if c.answer.len() < 128 << 10 => c.answer.push_str(t),
            Event::End(why) => {
                let name = c.sorted(why).filter(|n| !n.is_empty());
                let empty = self.st.draft(Field::Clone(Part::Name)).trim().is_empty();
                if let Some(n) = name.filter(|_| empty) {
                    self.st.drafts.insert(Field::Clone(Part::Name), TextBox::new(&n));
                }
                self.dirty |= topic::EDIT | topic::VIEW;
            }
            _ => {}
        }
        true
    }
    /// The service is another one, and nothing comes from the one before.
    pub fn clone_moved(&mut self) {
        if let Some(c) = &mut self.st.cloning {
            c.sorting = None;
        }
    }

    /// The list was moved or is about to be saved: whether its end has been seen.
    pub fn clone_scrolled(&mut self) -> bool {
        let list = self.st.cloning.as_ref().is_some_and(|c| !c.looking && c.open.is_none() && !c.reads);
        let Some(m) = self.shown.panel.as_ref().filter(|p| list && p.what == What::Clone).map(|p| p.monitor) else { return false };
        let page = self.screens.iter().find(|s| s.m.id == m).and_then(|s| s.surface(crate::overlay::Slot::Sheet)).filter(|s| s.what == What::Clone);
        let end = page.is_some_and(|s| !Sheet::away(&s.page));
        self.st.cloning.as_mut().is_some_and(|c| {
            c.read |= end;
            c.read
        })
    }
    fn save_clone(&mut self) {
        let name = Workspaces::named(self.st.draft(Field::Clone(Part::Name)));
        if name.is_empty() {
            return self.set_field(Some(Field::Clone(Part::Name)));
        }
        self.stop_sorting();
        let read = self.clone_scrolled();
        let was = self.st.clones_into().cloned().unwrap_or_default();
        let Some(c) = &self.st.cloning else { return };
        // It keeps the name it has, as it was written.
        let name = if was.id != 0 { was.name.clone() } else { name };
        let mut w = build(&c.items, &name, &was);
        if w.steps.len() > Workspaces::STEPS {
            return self.say(&name, tr("That is too much for one workspace. Take away some of the ticks"));
        }
        w.accepted = accepted(&was, &w, read);
        if !(if was.id != 0 { self.st.workspaces.change(w) } else { self.st.workspaces.keep(w) }) {
            return self.say(tr("Workspaces"), tr("There is no room for another one"));
        }
        self.end_clone();
        self.workspaces_changed();
        self.open(What::Workspaces, None, None);
    }
}
/// It starts without a question only if somebody has had all of it on the screen, and if what was in it before was allowed. Otherwise it is
/// shown before its first time, like one from a file.
fn accepted(was: &Workspace, now: &Workspace, read: bool) -> String {
    let known = was.steps.is_empty() || was.accepted == sum(was);
    if read && known {
        sum(now)
    } else {
        String::new()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::render::{answer, evening};
    use smooth_core::ai::Failure;

    pub fn hear(c: &mut Cloning, answer: &str) -> Option<String> {
        c.answer = answer.into();
        c.sorted(&Why::Done)
    }

    #[test]
    fn an_answer_sorts_or_changes_nothing() {
        let mut c = evening();
        let (was, good) = (c.items.clone(), answer(&c));
        for bad in ["", "no", r#"{"groups":[{"items":[{"n":77}]}]}"#] {
            assert!(hear(&mut c, bad).is_none() && c.items == was && !c.failed.is_empty() && c.before.is_none(), "{bad}");
        }
        assert!(c.sorted(&Why::Failed(Failure::new(Fault::Offline))).is_none() && c.failed == Fault::Offline.text());
        c.read = true;
        assert_eq!(hear(&mut c, &good).as_deref(), Some("Shop"));
        assert!(c.items != was && c.before.as_ref() == Some(&was) && c.failed.is_empty());
        assert!(!c.read, "the names in it are new");
    }
    #[test]
    fn what_is_in_the_fields_is_what_it_becomes() {
        let mut st = crate::ui::tests::state();
        assert!(st.cloned_step().is_none());
        let mut c = evening();
        let i = c.items.iter().find(|i| i.step.whole() == "npm run dev").unwrap().step.clone();
        c.open = Some((i.id, i));
        st.cloning = Some(c);
        for (p, t) in [(Part::Main, "npm run dev -- --host"), (Part::StepName, " Site "), (Part::StepFolder, r"C:\other")] {
            st.drafts.insert(Field::Clone(p), TextBox::new(t));
        }
        let s = st.cloned_step().unwrap();
        assert_eq!((s.whole().as_str(), s.name.as_str(), s.folder.as_deref()), ("npm run dev -- --host", "Site", Some(r"C:\other")));
        assert!(s.what.lasts());
    }
    #[test]
    fn what_nobody_has_read_is_asked_about() {
        let w = build(&evening().items, "Shop", &Workspace::default());
        assert_eq!(accepted(&Workspace::default(), &w, true), sum(&w));
        assert_eq!(accepted(&Workspace::default(), &w, false), "");
        // One from a file that was never allowed does not become allowed by this.
        assert_eq!(accepted(&w, &w, true), "");
        assert_eq!(accepted(&Workspace { accepted: sum(&w), ..w.clone() }, &w, true), sum(&w));
    }
}
