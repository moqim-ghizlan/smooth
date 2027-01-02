//! Making and changing workspaces by hand. What somebody has written here they have read, so it may start without asking again.
use crate::app::App;
use crate::jobs::Msg;
use crate::runs::sum;
use crate::state::*;
use crate::views::topic;
use smooth_core::edit::TextBox;
use smooth_core::edits::{texts, with, Kind};
use smooth_core::i18n::tr;
use smooth_core::steps::{Shell, Step, What as Does};
use smooth_core::workspaces::{Workspace, Workspaces};
use smooth_platform::util;

/// A field of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Name,
    Folder,
    StepName,
    /// What a step is about, and the other thing to say about it.
    Main,
    More,
    StepFolder,
}
/// What can be done there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    /// Begin with nothing, or with the workspace of that number.
    New,
    Open(u64),
    Copy(u64),
    Add(Kind),
    Step(usize),
    /// From a step to the list of them.
    Back,
    Up(usize),
    Down(usize),
    Remove(usize),
    Shell(Shell),
    Shown(bool),
    /// Choose a folder or a program for that field.
    Pick(Part),
    Save,
    Cancel,
}
/// The workspace that is being changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editing {
    /// As it was before. Without a number it is a new one.
    pub was: Workspace,
    pub now: Workspace,
    /// The step whose fields are there.
    pub step: Option<usize>,
}

impl State {
    /// The workspace with everything that is in the fields by now.
    pub fn edited(&self) -> Option<Workspace> {
        let e = self.editing.as_ref()?;
        let text = |p| self.draft(Field::Edit(p));
        let mut w = e.now.clone();
        let Some(s) = e.step.and_then(|n| w.steps.get_mut(n)) else {
            (w.name, w.folder) = (text(Part::Name).trim().into(), text(Part::Folder).trim().into());
            return Some(w);
        };
        s.name = text(Part::StepName).trim().into();
        s.what = with(&s.what, [text(Part::Main), text(Part::More)]);
        if Kind::of(&s.what).is_some_and(Kind::has_folder) {
            s.folder = Some(text(Part::StepFolder).trim()).filter(|f| !f.is_empty()).map(String::from);
        }
        Some(w)
    }
}

impl App {
    pub fn edit_workspace(&mut self, e: Edit) {
        match e {
            Edit::New => return self.begin_edit(Workspace::default()),
            Edit::Open(id) => {
                let w = self.st.workspaces.by_id(id).cloned();
                return w.into_iter().for_each(|w| self.begin_edit(w));
            }
            Edit::Copy(id) => {
                return match self.st.workspaces.copy(id) {
                    Some(_) => self.workspaces_changed(),
                    None => self.say(tr("Workspaces"), tr("There is no room for another one")),
                }
            }
            Edit::Cancel => {
                self.st.editing = None;
                return self.open(What::Workspaces, None, None);
            }
            Edit::Save => return self.save_edit(),
            Edit::Pick(part) => return self.pick(part),
            _ => {}
        }
        // What is in the fields counts, and after that the fields are about something else.
        let Some(w) = self.st.edited() else { return };
        let Some(now) = self.st.editing.as_mut() else { return };
        now.now = w;
        let steps = &mut now.now.steps;
        match e {
            Edit::Add(kind) if steps.len() < Workspaces::STEPS => {
                steps.push(Step::new(kind.empty()));
                now.step = Some(steps.len() - 1);
            }
            Edit::Step(n) if steps.get(n).is_some_and(|s| Kind::of(&s.what).is_some()) => now.step = Some(n),
            Edit::Back => {
                // Nothing was written into it.
                if let Some(n) = now.step.take().filter(|n| steps.get(*n).is_some_and(blank)) {
                    steps.remove(n);
                }
            }
            Edit::Up(n) if n > 0 && n < steps.len() => steps.swap(n - 1, n),
            Edit::Down(n) if n + 1 < steps.len() => steps.swap(n, n + 1),
            Edit::Remove(n) if n < steps.len() => {
                steps.remove(n);
                now.step = None;
            }
            Edit::Shell(to) => {
                if let Some(Does::Run { shell, .. }) = now.step.map(|n| &mut steps[n].what) {
                    *shell = to;
                }
            }
            Edit::Shown(on) => {
                if let Some(Does::Run { shown, .. }) = now.step.map(|n| &mut steps[n].what) {
                    *shown = on;
                }
            }
            _ => {}
        }
        self.fill_fields(!matches!(e, Edit::Shell(_) | Edit::Shown(_)));
    }
    /// A proposal of an AI, to go on with by hand. `was` is the workspace it changes, if there is one.
    pub fn edit_proposal(&mut self, was: Option<Workspace>, now: Workspace) {
        self.st.editing = Some(Editing { was: was.unwrap_or_default(), now, step: None });
        self.open(What::Edit, None, None);
        self.fill_fields(true);
    }
    /// What was written and not saved is still there when the same one is opened again.
    fn begin_edit(&mut self, was: Workspace) {
        let fresh = self.st.editing.as_ref().is_none_or(|e| e.was != was);
        if fresh {
            self.st.editing = Some(Editing { now: was.clone(), was, step: None });
        }
        self.open(What::Edit, None, None);
        if fresh {
            self.fill_fields(true);
        }
    }
    /// `go`: the caret goes to the first field, if that is empty.
    fn fill_fields(&mut self, go: bool) {
        let Some(e) = &self.st.editing else { return };
        let all = match e.step.and_then(|n| e.now.steps.get(n)) {
            Some(s) => {
                let [main, more] = texts(&s.what);
                vec![(Part::Main, main), (Part::More, more), (Part::StepName, s.name.clone()), (Part::StepFolder, s.folder.clone().unwrap_or_default())]
            }
            None => vec![(Part::Name, e.now.name.clone()), (Part::Folder, e.now.folder.clone())],
        };
        let first = (go && all[0].1.is_empty()).then_some(all[0].0).map(Field::Edit);
        if go {
            self.set_field(None);
        }
        for (p, t) in all {
            self.st.drafts.insert(Field::Edit(p), TextBox::new(&t));
        }
        if go {
            self.show_focus(None);
            self.set_field(first);
        }
        self.dirty |= topic::EDIT | topic::VIEW;
    }
    fn save_edit(&mut self) {
        let (Some(mut w), Some(e)) = (self.st.edited(), &self.st.editing) else { return };
        w.name = Workspaces::named(&w.name);
        if w.name.is_empty() {
            return self.set_field(Some(Field::Edit(Part::Name)));
        }
        if self.st.workspaces.get(&w.name).is_some_and(|x| x.id != e.was.id) {
            return self.say(&w.name, tr("There is one with this name already"));
        }
        // One that came from elsewhere and was never allowed has more in it than what is written here in short.
        let known = e.was.id == 0 || e.was.steps.is_empty() || e.was.accepted == sum(&e.was);
        w.accepted = if known { sum(&w) } else { String::new() };
        // Gone in the meantime, it is a new one again.
        let there = self.st.workspaces.by_id(w.id).is_some();
        let (id, name) = (w.id, w.name.clone());
        if !(if there { self.st.workspaces.change(w) } else { self.st.workspaces.keep(w) }) {
            return self.say(tr("Workspaces"), tr("There is no room for another one"));
        }
        if let Some(l) = self.st.live_mut(id) {
            l.workspace.name = name;
        }
        self.st.editing = None;
        self.workspaces_changed();
        self.open(What::Workspaces, None, None);
    }
    pub fn pick(&mut self, part: Part) {
        let link = self.link.clone();
        util::thread("pick", move || {
            if let Some(p) = if part == Part::Main { crate::pick::program() } else { crate::pick::folder() } {
                link.send(Msg::Chosen(part, p));
            }
        });
    }
    pub fn picked_for(&mut self, part: Part, path: String) {
        if self.panel() == Some(&What::Clone) {
            return self.clone_picked(part, path);
        }
        // The field may be gone, or about another step.
        let there = self.st.editing.as_ref().is_some_and(|e| match part {
            Part::Name | Part::Folder => e.step.is_none(),
            Part::Main => e.step.and_then(|n| e.now.steps.get(n)).is_some_and(|s| matches!(s.what, Does::App { .. })),
            _ => e.step.is_some(),
        });
        if there && self.panel() == Some(&What::Edit) {
            self.st.drafts.insert(Field::Edit(part), TextBox::new(&path));
            self.dirty |= topic::EDIT | topic::VIEW;
        }
    }
}

/// Nobody has written anything into it.
fn blank(s: &Step) -> bool {
    s.name.is_empty() && s.folder.is_none() && Kind::of(&s.what).is_some_and(|k| k != Kind::Pause && texts(&s.what)[0].is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_the_fields_is_what_is_kept() {
        let mut st = crate::ui::tests::state();
        assert!(st.edited().is_none());
        let now = Workspace { steps: vec![Step::new(Kind::Server.empty()), Step::new(Kind::Port.empty())], ..Default::default() };
        st.editing = Some(Editing { now, ..Default::default() });
        let put = |st: &mut State, all: &[(Part, &str)]| all.iter().for_each(|(p, t)| drop(st.drafts.insert(Field::Edit(*p), TextBox::new(t))));
        put(&mut st, &[(Part::Name, " Shop "), (Part::Folder, r"C:\shop"), (Part::Main, "not about this")]);
        let w = st.edited().unwrap();
        assert!(w.name == "Shop" && w.folder == r"C:\shop" && blank(&w.steps[0]));
        st.editing.as_mut().unwrap().step = Some(0);
        put(&mut st, &[(Part::Main, "npm run dev"), (Part::More, ""), (Part::StepName, "Site"), (Part::StepFolder, "client")]);
        let w = st.edited().unwrap();
        assert!(w.name.is_empty(), "those fields are not there now");
        assert_eq!((w.steps[0].brief().as_str(), w.steps[0].name.as_str(), w.steps[0].folder.as_deref()), ("npm run dev", "Site", Some("client")));
        assert!(w.steps[0].what.lasts() && !blank(&w.steps[0]) && blank(&w.steps[1]));
    }
}
