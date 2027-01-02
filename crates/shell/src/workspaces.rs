//! Keeping where the windows are, and putting them back. Nothing is closed or started here, and what Windows does not let us
//! move stays where it is.
use crate::app::App;
use crate::jobs::Msg;
use crate::state::*;
use crate::views::topic;
use smooth_core::edit::TextBox;
use smooth_core::i18n::{pair, tr};
use smooth_core::workspaces::{self, near, Place, Workspace, Workspaces};
use smooth_core::{rect, Rect};
use smooth_platform::wins::{self, Stand};
use smooth_platform::{taskbar, util};
use std::time::Duration;

/// A window this close to its place is there.
const RIGHT: f32 = 2.0;
/// Some only come in certain sizes, such as a terminal in whole letters.
const CLOSE: f32 = 48.0;

/// Where a window of an app is to go.
struct Target {
    app: String,
    monitor: isize,
    seen: Rect,
    maximized: bool,
    minimized: bool,
}
impl Target {
    fn reached(&self, s: &Stand, by: f32) -> bool {
        if self.minimized || s.minimized {
            return self.minimized == s.minimized;
        }
        self.maximized == s.maximized && if s.maximized { self.monitor == s.monitor } else { near(self.seen, s.seen, by) }
    }
}
/// What came of it, in windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub there: usize,
    pub missing: usize,
    pub stayed: usize,
}
impl Outcome {
    pub fn text(self) -> String {
        let parts = [(tr("In place"), self.there), (tr("Not open"), self.missing), (tr("Would not move"), self.stayed)];
        parts.into_iter().filter(|p| p.1 > 0).map(|(what, n)| pair(what, n)).collect::<Vec<_>>().join(" · ")
    }
}

fn room(monitor: isize) -> Option<Rect> {
    taskbar::work_area(monitor).map(|(l, t, r, b)| rect(l as f32, t as f32, (r - l) as f32, (b - t) as f32))
}
/// Takes as long as the other programs need, so on a thread of its own. `open` from the front to the back.
fn put_back(wanted: &[Target], open: &[(isize, String, u32)]) -> Outcome {
    // The panel it was chosen from gives the keyboard back first.
    std::thread::sleep(Duration::from_millis(150));
    let raised = wins::elevated(std::process::id());
    let all: Vec<_> = open.iter().filter_map(|(h, app, pid)| wins::stand(*h).map(|s| (*h, app.as_str(), s, s.full || !raised && wins::elevated(*pid)))).collect();
    let of = |fixed| all.iter().filter(|w| w.3 == fixed).map(|w| (w.0, w.1, w.2.seen)).collect::<Vec<_>>();
    let places: Vec<_> = wanted.iter().map(|t| (t.app.as_str(), t.seen)).collect();
    let mut pairs = workspaces::pair(&places, &of(false));
    let left: Vec<_> = (0..places.len()).filter(|n| !pairs.iter().any(|p| p.0 == *n)).map(|n| places[n]).collect();
    let fixed = workspaces::pair(&left, &of(true)).len();
    // From the back: one that was minimised comes out in front of the others.
    pairs.sort_by_key(|p| std::cmp::Reverse(open.iter().position(|w| w.0 == p.1)));
    let away = |by| pairs.iter().filter(|(n, h)| !wins::stand(*h).is_some_and(|s| wanted[*n].reached(&s, by))).copied().collect::<Vec<_>>();
    let front = wins::foreground();
    // A second time for those whose edges could not be told while they were minimised, and never again: two programs that
    // want the same window somewhere else would not stop.
    for _ in 0..2 {
        let rest = away(RIGHT);
        if rest.is_empty() {
            break;
        }
        for (n, h) in rest {
            let t = &wanted[n];
            if t.minimized {
                wins::minimize(h);
            } else if let Some(l) = wins::landing_at(h, t.seen, t.monitor, t.maximized) {
                wins::move_to(h, &l);
            }
        }
        // None of them was waited for.
        std::thread::sleep(Duration::from_millis(600));
    }
    // To be maximised brings a window forward, and nobody asked for that.
    let now = wins::foreground();
    if now != front && pairs.iter().any(|p| p.1 == now) && wins::stand(front).is_some_and(|s| !s.minimized) {
        util::foreground(util::hwnd(front));
    }
    let stayed = away(CLOSE).len();
    Outcome { there: pairs.len() - stayed, missing: left.len() - fixed, stayed: stayed + fixed }
}

impl App {
    /// The windows on this desktop that have a place on the bar, from the front to the back.
    pub fn on_this_desktop(&self) -> Vec<(isize, String, u32)> {
        let st = &self.st;
        let seen = st.wins.iter().filter(|w| !wins::elsewhere(w.hwnd));
        seen.filter_map(|w| Some((w.hwnd, st.owner.get(&w.hwnd).filter(|id| !st.cfg.bar.hidden_apps.contains(id))?.clone(), w.pid))).collect()
    }
    /// What was typed is the name, either for the open windows or for the one that is to be called so.
    pub fn name_workspace(&mut self, name: &str) {
        let name = Workspaces::named(name);
        if name.is_empty() {
            return;
        }
        if let Some(from) = self.st.renames.clone() {
            if !self.st.workspaces.rename(&from, &name) {
                return self.say(&name, tr("There is one with this name already"));
            }
            if let Some(w) = self.st.workspaces.get(&name).and_then(|w| self.st.runs.iter_mut().find(|l| l.workspace.id == w.id)) {
                w.workspace.name.clone_from(&name);
            }
            self.workspaces_changed();
        } else if self.st.workspaces.get(&name).is_some() {
            let at = self.keyboard();
            self.act(Act::Open(What::Menu(Menu::ReplaceWorkspace(name))), at);
        } else {
            self.keep_windows(&name);
        }
    }
    /// Where a window is now. One that fills the whole screen has no place.
    pub fn place_of(&self, h: isize, app: &str) -> Option<Place> {
        let s = wins::stand(h).filter(|s| !s.full)?;
        let (room, screen) = (room(s.monitor)?, self.st.displays.iter().find(|d| d.monitor == s.monitor)?);
        Some(Place { app: app.into(), screen: screen.key.clone(), at: workspaces::share(s.seen, room), maximized: s.maximized && !s.minimized, minimized: s.minimized })
    }
    pub fn keep_windows(&mut self, name: &str) {
        let raised = wins::elevated(std::process::id());
        let all = self.on_this_desktop().into_iter().filter(|w| raised || !wins::elevated(w.2));
        let windows: Vec<Place> = all.filter_map(|(h, app, _)| self.place_of(h, &app)).collect();
        if windows.is_empty() {
            return self.say(tr("Workspaces"), tr("No windows"));
        }
        // What it starts stays with it.
        let was = self.st.workspaces.get(name).cloned().unwrap_or_default();
        if !self.st.workspaces.keep(Workspace { name: name.into(), windows, ..was }) {
            return self.say(tr("Workspaces"), tr("There is no room for another one"));
        }
        self.workspaces_changed();
    }
    pub fn rename_workspace(&mut self, name: String) {
        let mut text = TextBox::new(&name);
        text.select_all();
        self.st.drafts.insert(Field::Workspace, text);
        self.st.renames = Some(name);
        self.set_field(Some(Field::Workspace));
        self.dirty |= topic::EDIT | topic::VIEW;
    }
    pub fn forget_workspace(&mut self, name: &str) {
        let id = self.st.workspaces.get(name).map_or(0, |w| w.id);
        // Nobody could stop it any more.
        if self.st.live(id).is_some_and(|l| l.alive()) {
            return self.say(name, tr("Stop it first"));
        }
        self.forget_run(id);
        self.st.workspaces.remove(name);
        self.workspaces_changed();
    }
    pub fn workspaces_changed(&mut self) {
        self.st.renames = None;
        self.st.drafts.insert(Field::Workspace, TextBox::default());
        self.unsaved.workspaces = true;
        self.after(crate::app::Tick::Save, 400);
        self.dirty |= topic::EDIT | topic::VIEW;
    }
    pub fn put_windows_back(&mut self, name: String) {
        self.close(true);
        self.arrange_windows(name);
    }
    pub fn arrange_windows(&mut self, name: String) {
        if self.run.hands_off || std::mem::replace(&mut self.putting_back, true) {
            return;
        }
        let main = util::monitors().iter().find(|m| m.primary).map(|m| m.id);
        let wanted = self.st.workspaces.get(&name).into_iter().flat_map(|w| &w.windows).filter_map(|w| {
            // Those of a screen that is gone go to the main one.
            let monitor = self.st.displays.iter().find(|d| d.key == w.screen).map(|d| d.monitor).or(main)?;
            Some(Target { app: w.app.clone(), monitor, seen: workspaces::place(w.at, room(monitor)?), maximized: w.maximized, minimized: w.minimized })
        });
        let (wanted, open, link) = (wanted.collect::<Vec<_>>(), self.on_this_desktop(), self.link.clone());
        util::thread("workspace", move || {
            let done = put_back(&wanted, &open);
            link.send(Msg::PutBack(name, done));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_got_there_or_not() {
        let seen = rect(0.0, 0.0, 800.0, 600.0);
        let to = |maximized, minimized| Target { app: "a".into(), monitor: 1, seen, maximized, minimized };
        let s = Stand { monitor: 1, seen, maximized: false, minimized: false, full: false };
        assert!(to(false, false).reached(&s, 2.0));
        assert!(!to(true, false).reached(&s, 2.0) && !to(false, true).reached(&s, 2.0));
        let shifted = Stand { seen: seen.offset(10.0, 0.0), ..s };
        assert!(!to(false, false).reached(&shifted, 2.0) && to(false, false).reached(&shifted, 48.0));
        // Where a maximised one goes back to is not seen, but on which screen it is.
        let large = Stand { maximized: true, ..shifted };
        assert!(to(true, false).reached(&large, 2.0) && !to(true, false).reached(&Stand { monitor: 2, ..large }, 2.0));
        let hidden = Stand { minimized: true, ..shifted };
        assert!(to(false, true).reached(&hidden, 2.0) && !to(false, false).reached(&hidden, 2.0));
        assert!(to(true, true).reached(&hidden, 2.0));
    }
    #[test]
    fn only_what_happened_is_said() {
        assert_eq!(Outcome { there: 4, ..Default::default() }.text(), "In place: 4");
        assert_eq!(Outcome { there: 3, missing: 1, stayed: 2 }.text(), "In place: 3 · Not open: 1 · Would not move: 2");
        assert_eq!(put_back(&[Target { app: "a".into(), monitor: 1, seen: rect(0.0, 0.0, 800.0, 600.0), maximized: false, minimized: false }], &[]), Outcome { missing: 1, ..Default::default() });
    }
}
