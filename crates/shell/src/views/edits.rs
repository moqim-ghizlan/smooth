//! The page where a workspace is made: its name, its folder and the list of its steps, or the fields of one of them.
use crate::edits::{Edit, Part};
use crate::runs::problem;
use crate::state::*;
use crate::ui::{g, Ctx, Kind as Look, Ui};
use smooth_core::edits::Kind;
use smooth_core::i18n::tr;
use smooth_core::rect;
use smooth_core::steps::{Problem, Shell, Step, What as Does};
use smooth_core::workspaces::{Workspace, Workspaces};
use smooth_core::Rect;

const W: f32 = 500.0;
const PAD: f32 = 22.0;
const HEAD: f32 = 42.0;
/// A field with its name above it.
const FIELD: f32 = 62.0;
const ROW: f32 = 46.0;
/// Two rows of buttons, one for each kind of step.
const KINDS: f32 = 78.0;
const SHELLS: f32 = 42.0;
const NOTE: f32 = 36.0;
const FOOT: f32 = 38.0;

pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::App => tr("App"),
        Kind::Server => tr("Server"),
        Kind::Command => tr("Command"),
        Kind::Pages => tr("Web pages"),
        Kind::Port => tr("Port"),
        Kind::Pause => tr("Pause"),
    }
}
/// The fields of a step, and what they are called.
pub fn fields(k: Kind) -> Vec<(Part, &'static str)> {
    let mut v = match k {
        Kind::App => vec![(Part::Main, tr("App")), (Part::More, tr("Arguments"))],
        Kind::Server | Kind::Command => vec![(Part::Main, tr("Command"))],
        Kind::Pages => vec![(Part::Main, tr("Web pages")), (Part::More, tr("Browser"))],
        Kind::Port => vec![(Part::Main, tr("Port")), (Part::More, tr("Seconds"))],
        Kind::Pause => vec![(Part::Main, tr("Seconds"))],
    };
    if k.has_folder() {
        v.push((Part::StepFolder, tr("Folder")));
    }
    v.push((Part::StepName, tr("Name")));
    v
}
/// An example, which is the same in every language.
pub fn example(k: Option<Kind>, p: Part) -> &'static str {
    match (k, p) {
        (Some(Kind::App), Part::Main) => "code",
        (Some(Kind::App), Part::More) => "-n .",
        (Some(Kind::Server), Part::Main) => "npm run dev",
        (Some(Kind::Command), Part::Main) => "npm install",
        (Some(Kind::Pages), Part::Main) => "localhost:5173 localhost:8000/admin",
        (Some(Kind::Pages), Part::More) => "chrome",
        (Some(Kind::Port), Part::Main) => "5173",
        (Some(Kind::Port), Part::More) => "60",
        (Some(Kind::Pause), Part::Main) => "5",
        _ => "",
    }
}
fn is_run(s: &Step) -> bool {
    matches!(s.what, Does::Run { .. })
}
/// What is wrong with a step, the folder aside, as nobody has looked for it yet; and whether it is more than a warning.
fn notes(w: &Workspace, s: &Step) -> Vec<(String, bool)> {
    let one = Workspace { steps: vec![s.clone()], folder: w.folder.clone(), ..Default::default() };
    let mut v: Vec<_> = one.problems(|_| true).iter().map(|p| (problem(&p.1), true)).collect();
    if !one.secrets().is_empty() {
        v.push((tr("There may be a password in it").into(), false));
    }
    v
}
/// The same while it is being written, when nobody has to be told that it is not finished.
fn said(w: &Workspace, s: &Step) -> Vec<(String, bool)> {
    let one = Workspace { steps: vec![s.clone()], folder: w.folder.clone(), ..Default::default() };
    if one.problems(|_| true).iter().any(|p| p.1 == Problem::Empty) {
        return vec![];
    }
    let mut v = notes(w, s);
    v.truncate(3);
    v
}
fn open_step<'a>(st: &State, w: &'a Workspace) -> Option<(usize, &'a Step, Kind)> {
    let n = st.editing.as_ref()?.step?;
    let s = w.steps.get(n)?;
    Some((n, s, Kind::of(&s.what)?))
}

/// Whether one step is open instead of the list of them.
pub fn in_step(st: &State) -> bool {
    st.edited().is_some_and(|w| open_step(st, &w).is_some())
}
pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let Some(w) = st.edited() else { return (W, 200.0) };
    let inner = match open_step(st, &w) {
        Some((_, s, k)) => fields(k).len() as f32 * FIELD + if is_run(s) { 2.0 * SHELLS } else { 0.0 } + said(&w, s).len() as f32 * NOTE,
        None => 2.0 * FIELD + (w.steps.len().max(2) as f32) * ROW + 10.0 + KINDS,
    };
    (W, (PAD + HEAD + inner + 14.0 + FOOT + PAD).min(ctx.h - 90.0))
}
fn field(ui: &mut Ui, mut r: Rect, k: Option<Kind>, part: Part, label: &str) {
    ui.text(label, r.cut_top(18.0), 11.5, 600, ui.c.dim);
    let mut line = r.cut_top(36.0);
    let picks = matches!(part, Part::Folder | Part::StepFolder) || k == Some(Kind::App) && part == Part::Main;
    if picks {
        let b = line.cut_right(36.0);
        line.cut_right(6.0);
        ui.icon_button(b, if part == Part::Main { g::APPS } else { g::FOLDER }, if part == Part::Main { tr("Programs") } else { tr("Folder") }, Act::Edits(Edit::Pick(part)));
    }
    let n = ui.out.spots.len();
    ui.field(line, Field::Edit(part), example(k, part), None, 13.0);
    // The example says nothing to whoever cannot see it.
    ui.out.spots[n].label = label.into();
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = st.edited() else { return };
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(HEAD);
    ui.icon_button(rect(head.right() - 26.0, head.y - 3.0, 30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    head.cut_right(34.0);
    let mut foot = a.cut_bottom(FOOT);
    a.cut_bottom(14.0);
    let mut last = |ui: &mut Ui, label: &str, kind, act| {
        let w = (ui.p.measure(label, 13.0, 600) + 32.0).max(84.0);
        ui.button(foot.cut_right(w), None, label, kind, Act::Edits(act));
        foot.cut_right(6.0);
    };
    let Some((n, s, k)) = open_step(st, &w) else {
        let title = if w.id == 0 { tr("New workspace") } else { tr("Edit") };
        ui.text(title, rect(head.x, head.y, head.w, 24.0), 17.0, 600, c.text);
        field(ui, a.cut_top(FIELD), None, Part::Name, tr("Name"));
        field(ui, a.cut_top(FIELD), None, Part::Folder, tr("Folder"));
        let kinds = a.cut_bottom(KINDS);
        a.cut_bottom(10.0);
        if w.steps.len() < Workspaces::STEPS {
            let (cell, high) = ((kinds.w - 12.0) / 3.0, (KINDS - 6.0) / 2.0);
            for (i, k) in Kind::ALL.into_iter().enumerate() {
                let at = rect(kinds.x + (i % 3) as f32 * (cell + 6.0), kinds.y + (i / 3) as f32 * (high + 6.0), cell, high);
                ui.button(at, Some(g::ADD), kind_name(k), Look::Normal, Act::Edits(Edit::Add(k)));
            }
        }
        if w.steps.is_empty() {
            ui.empty(a, g::PLAY, tr("Nothing here yet"), "");
        } else {
            ui.out.body = Some((a, w.steps.len() as f32 * ROW));
        }
        if !(w.steps.is_empty() && w.windows.is_empty()) {
            last(ui, tr("Save"), Look::Primary, Edit::Save);
        }
        last(ui, tr("Cancel"), Look::Quiet, Edit::Cancel);
        return;
    };
    ui.icon_button(rect(head.x - 6.0, head.y - 3.0, 30.0, 30.0), g::BACK, tr("Back"), Act::Edits(Edit::Back));
    ui.text(kind_name(k), rect(head.x + 32.0, head.y, head.w - 32.0, 24.0), 17.0, 600, c.text);
    for (part, label) in fields(k) {
        field(ui, a.cut_top(FIELD), Some(k), part, label);
    }
    if let Does::Run { shell, shown, .. } = s.what {
        let all = [(Shell::PowerShell, "PowerShell"), (Shell::Cmd, "cmd")].map(|(to, label)| (label.to_string(), shell == to, Act::Edits(Edit::Shell(to))));
        ui.segments(a.cut_top(SHELLS).inset(0.0, 4.0), &all);
        let r = a.cut_top(SHELLS).inset(0.0, 4.0);
        ui.text(tr("In a window of its own"), rect(r.x + 2.0, r.y, r.w - 56.0, r.h), 13.0, 400, c.text);
        ui.toggle(r, 2.0, 12.0, shown, tr("In a window of its own"), Act::Edits(Edit::Shown(!shown)));
    }
    for (t, bad) in said(&w, s) {
        ui.para(&t, a.cut_top(NOTE).inset(2.0, 2.0), 12.0, if bad { c.bad } else { c.warn });
    }
    last(ui, tr("Continue"), Look::Primary, Edit::Back);
    last(ui, tr("Remove"), Look::Quiet, Edit::Remove(n));
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = st.edited() else { return };
    if open_step(st, &w).is_some() {
        return;
    }
    let mut a = ui.p.area();
    let last = w.steps.len().saturating_sub(1);
    for (n, s) in w.steps.iter().enumerate() {
        let r = a.cut_top(ROW).inset(0.0, 2.0);
        let (title, notes) = (s.title(), notes(&w, s));
        if Kind::of(&s.what).is_some() {
            ui.spot(r, &title, 12.0, Act::Edits(Edit::Step(n))).detail = tr("Edit").into();
        }
        let mut q = r.inset(8.0, 0.0);
        ui.p.icon(super::runs::sign(s), q.cut_left(24.0), 15.0, c.dim);
        q.cut_left(8.0);
        for (there, glyph, label, act) in [(true, g::CLOSE, tr("Remove"), Edit::Remove(n)), (n < last, g::DOWN, tr("Move down"), Edit::Down(n)), (n > 0, g::UP, tr("Move up"), Edit::Up(n))] {
            let b = q.cut_right(28.0).center(28.0, 28.0);
            if there {
                ui.icon_button(b, glyph, label, Act::Edits(act)).detail = title.clone();
            }
        }
        q.cut_right(6.0);
        let (sub, ink) = match notes.into_iter().next() {
            Some((t, bad)) => (t, if bad { c.bad } else { c.warn }),
            None => (s.whole(), c.faint),
        };
        // Without a name both lines would say the same.
        if sub == title {
            ui.text(&title, q, 13.0, 400, c.text);
        } else {
            ui.text(&title, rect(q.x, q.y + 4.0, q.w, 18.0), 13.0, 400, c.text);
            ui.text(&sub, rect(q.x, q.y + 22.0, q.w, 16.0), 11.5, 400, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::Editing;
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::edit::TextBox;

    fn labels(st: &State) -> Vec<String> {
        let (e, ctx) = (Easel::new(), screen(900.0));
        let s = size(st, ctx);
        let mut all: Vec<String> = e.draw(st, ctx, s, draw).spots.into_iter().map(|s| s.label).collect();
        all.extend(e.draw(st, ctx, (s.0 - 2.0 * PAD, 400.0), body).spots.into_iter().map(|s| s.label));
        all
    }
    #[test]
    fn a_workspace_can_be_made_from_nothing() {
        let mut st = state();
        st.editing = Some(Editing::default());
        assert_eq!(labels(&st), ["Close", "Name", "Folder", "Folder", "App", "Server", "Command", "Web pages", "Port", "Pause", "Cancel"], "there is nothing to save");
        let e = st.editing.as_mut().unwrap();
        e.now.steps = vec![Step::new(Kind::Server.empty()), Step::new(Kind::Pause.empty())];
        assert!(labels(&st).contains(&"Save".into()));
        assert_eq!(labels(&st).iter().filter(|l| l.starts_with("Move")).count(), 2, "the first cannot go up, nor the last down");
        st.editing.as_mut().unwrap().step = Some(0);
        assert_eq!(labels(&st), ["Close", "Back", "Command", "Folder", "Folder", "Name", "PowerShell", "cmd", "In a window of its own", "Continue", "Remove"]);
    }
    #[test]
    fn a_mistake_is_said_while_it_can_be_mended() {
        let mut st = state();
        st.editing = Some(Editing { now: Workspace { steps: vec![Step::new(Kind::Server.empty())], ..Default::default() }, step: Some(0), ..Default::default() });
        let high = |st: &State| size(st, screen(900.0)).1;
        let empty = high(&st);
        st.drafts.insert(Field::Edit(Part::Main), TextBox::new("npm run dev"));
        assert_eq!(high(&st), empty);
        st.drafts.insert(Field::Edit(Part::Main), TextBox::new("npm install && npm run dev"));
        assert_eq!(high(&st), empty + NOTE);
    }
}
