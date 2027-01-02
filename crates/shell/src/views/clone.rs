//! The page with what is open now: each thing with what it is known from and a box to tick, or the fields of one of them.
use super::edits::{example, fields, kind_name};
use super::runs::sign;
use crate::clone::{Cloning, Do};
use crate::edits::Part;
use crate::runs::problem;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::clone::{already, sort, From, Item, Note};
use smooth_core::color::Color;
use smooth_core::edits::Kind as Sort;
use smooth_core::i18n::{pair, tr};
use smooth_core::rect;
use smooth_core::steps::{plainly, Shell, Step, What as Does};
use smooth_core::workspaces::Workspace;

const W: f32 = 540.0;
const PAD: f32 = 22.0;
const HEAD: f32 = 42.0;
const FIELD: f32 = 62.0;
const SHELLS: f32 = 42.0;
const NOTE: f32 = 36.0;
const FOOT: f32 = 38.0;
const EMPTY: f32 = 150.0;
/// Left of the words of a row: the box and the sign. And right of them: the pen.
const LEFT: f32 = 62.0;
const RIGHT: f32 = 36.0;
/// So many titles of other tabs are shown.
const TABS: usize = 3;

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Group,
    Name,
    Text,
    Dim,
    Warn,
    Bad,
}
impl Ink {
    fn font(self) -> (f32, u16) {
        match self {
            Ink::Group | Ink::Name => (13.0, 600),
            Ink::Text => (13.0, 400),
            _ => (12.0, 400),
        }
    }
}

fn known_from(f: From) -> &'static str {
    match f {
        From::Window => tr("the window"),
        From::Title => tr("the title of the window"),
        From::List => tr("the list the editor keeps"),
        From::Command => tr("the program that is running"),
        From::Address => tr("the address bar"),
        From::Explorer => tr("the folder that is shown"),
    }
}
fn said(n: &Note) -> Vec<(String, Ink)> {
    let one = |t: &str| vec![(t.to_string(), Ink::Warn)];
    match n {
        Note::Secret => one(tr("There may be a password in it")),
        Note::Cut => vec![(tr("Something that looked like a key was taken off the address").into(), Ink::Dim)],
        Note::NoFolder => one(tr("Windows does not say in which folder it runs. Write it down with the pen")),
        Note::Unclear => one(tr("It is not clear whether this is to be started again")),
        Note::Risky(v) if v.is_empty() => one(tr("This command cannot be looked through")),
        Note::Risky(v) => v.iter().map(|w| (super::chat::warning(*w).to_string(), Ink::Warn)).collect(),
        Note::Unsure => vec![(tr("This may be a private window, so its address was left alone").into(), Ink::Dim)],
        Note::Aside => vec![(tr("The AI thinks that this is about something else").into(), Ink::Dim)],
    }
}
/// What is said about one, each line whole: what is saved has to be read.
fn facts(i: &Item, last: Option<&Item>, was: Option<&Workspace>) -> Vec<(String, Ink)> {
    let s = &i.step;
    let mut out = vec![];
    if !i.group.is_empty() && last.is_none_or(|l| l.group != i.group) {
        out.push((i.group.clone(), Ink::Group));
    }
    if s.title() != s.whole() {
        out.push((s.title(), Ink::Name));
    }
    out.push((s.whole(), Ink::Text));
    out.extend(s.folder.as_ref().map(|f| (pair(tr("Folder"), plainly(f)), Ink::Dim)));
    out.extend(i.port.map(|p| (pair(tr("The pages wait for port"), p), Ink::Dim)));
    let from = pair(tr("Known from"), known_from(i.from));
    out.push((if i.sure { from } else { format!("{from} · {}", tr("only likely")) }, Ink::Dim));
    if !i.tabs.is_empty() {
        let more = i.tabs.len().saturating_sub(TABS);
        let all = i.tabs.iter().take(TABS).cloned().chain((more > 0).then(|| format!("+{more}"))).collect::<Vec<_>>().join(" · ");
        out.push((pair(tr("Other tabs, which are not kept"), all), Ink::Dim));
    }
    if was.is_some_and(|w| already(w, i)) {
        out.push((tr("Already in this workspace").into(), Ink::Dim));
    }
    out.extend(i.notes.iter().flat_map(said));
    out.extend(problems(s).into_iter().map(|p| (p, Ink::Bad)));
    out
}
fn problems(s: &Step) -> Vec<String> {
    Workspace { steps: vec![s.clone()], ..Default::default() }.problems(|_| true).iter().map(|p| problem(&p.1)).collect()
}
fn lines_high(sh: &Shared, all: &[(String, Ink)], w: f32) -> f32 {
    all.iter().map(|(t, i)| sh.measure(t, i.font().0, i.font().1, Some(w)).1.ceil() + 3.0).sum::<f32>()
}
fn row_high(sh: &Shared, all: &[(String, Ink)], w: f32) -> f32 {
    (lines_high(sh, all, w - LEFT - RIGHT) + 15.0).max(44.0)
}
fn rows<'a>(c: &'a Cloning, was: Option<&Workspace>) -> Vec<(&'a Item, Vec<(String, Ink)>)> {
    c.items.iter().enumerate().map(|(n, i)| (i, facts(i, n.checked_sub(1).map(|l| &c.items[l]), was))).collect()
}
fn list_high(st: &State, c: &Cloning, sh: &Shared, w: f32) -> f32 {
    rows(c, st.clones_into()).iter().map(|r| row_high(sh, &r.1, w)).sum()
}
/// What there is to say about all of it.
fn notices(st: &State, c: &Cloning) -> Vec<(String, Ink)> {
    let mut out = vec![];
    if let Some(w) = st.clones_into() {
        let mut t = pair(tr("What is ticked is added to"), &w.name);
        if !w.steps.is_empty() {
            t = format!("{t} · {}", tr("What it has stays as it is"));
        }
        out.push((t, Ink::Dim));
    }
    if !c.missing.is_empty() {
        out.push((pair(tr("Not open"), c.missing.join(", ")), Ink::Warn));
    }
    if c.private > 0 {
        out.push((pair(tr("Private windows, of which nothing was taken"), c.private), Ink::Dim));
    }
    if c.raised > 0 {
        out.push((pair(tr("Left out, as it runs as administrator"), c.raised), Ink::Dim));
    }
    if !c.failed.is_empty() {
        out.push((c.failed.clone(), Ink::Bad));
    }
    out
}
fn step_notes(s: &Step) -> Vec<(String, Ink)> {
    let w = Workspace { steps: vec![s.clone()], ..Default::default() };
    // Nobody has to be told that it is not finished.
    if w.problems(|_| true).iter().any(|p| p.1 == smooth_core::steps::Problem::Empty) {
        return vec![];
    }
    let mut v: Vec<_> = problems(s).into_iter().map(|p| (p, Ink::Bad)).collect();
    v.extend((!w.secrets().is_empty()).then(|| (tr("There may be a password in it").to_string(), Ink::Warn)));
    v.truncate(3);
    v
}
fn is_run(s: &Step) -> bool {
    matches!(s.what, Does::Run { .. })
}
/// Something can be sent to somebody.
fn has_ai(st: &State) -> bool {
    st.assistant.ready && !st.cfg.assistant.model.is_empty()
}

/// The fields of one do not scroll.
pub fn in_step(st: &State) -> bool {
    st.cloning.as_ref().is_some_and(|c| c.open.is_some())
}
pub fn size(st: &State, sh: &Shared, ctx: Ctx) -> (f32, f32) {
    let Some(c) = &st.cloning else { return (W, 200.0) };
    let w = W - 2.0 * PAD;
    let inner = if let Some(s) = st.cloned_step() {
        Sort::of(&s.what).map_or(0.0, |k| fields(k).len() as f32 * FIELD) + if is_run(&s) { 2.0 * SHELLS } else { 0.0 } + step_notes(&s).len() as f32 * NOTE
    } else if c.reads {
        sent(c).iter().map(|t| sh.measure(t, 12.0, 400, Some(w)).1.ceil() + 8.0).sum::<f32>() + 48.0
    } else {
        let list = if c.items.is_empty() { EMPTY } else { list_high(st, c, sh, w) };
        FIELD + lines_high(sh, &notices(st, c), w) + 6.0 + list
    };
    (W, (PAD + HEAD + inner + 14.0 + FOOT + PAD).min(ctx.h - 90.0))
}
fn sent(c: &Cloning) -> Vec<String> {
    sort::text(&c.items).lines().map(String::from).collect()
}
fn ink(ui: &Ui, i: Ink) -> Color {
    let c = ui.c;
    match i {
        Ink::Group => c.accent,
        Ink::Name | Ink::Text => c.text,
        Ink::Dim => c.dim,
        Ink::Warn => c.warn,
        Ink::Bad => c.bad,
    }
}
fn lines(ui: &mut Ui, all: &[(String, Ink)], a: &mut smooth_core::Rect) {
    for (t, i) in all {
        let (size, weight) = i.font();
        let at = a.cut_top(ui.p.height(t, size, weight, a.w).ceil() + 3.0);
        match i {
            Ink::Name | Ink::Group => ui.text(t, at, size, weight, ink(ui, *i)),
            _ => drop(ui.para(t, at, size, ink(ui, *i))),
        }
    }
}
fn field(ui: &mut Ui, mut r: smooth_core::Rect, k: Option<Sort>, part: Part, label: &str) {
    ui.text(label, r.cut_top(18.0), 11.5, 600, ui.c.dim);
    let mut line = r.cut_top(36.0);
    let program = k == Some(Sort::App) && part == Part::Main;
    if program || part == Part::StepFolder {
        let b = line.cut_right(36.0);
        line.cut_right(6.0);
        let (glyph, says) = if program { (g::APPS, tr("Programs")) } else { (g::FOLDER, tr("Folder")) };
        ui.icon_button(b, glyph, says, Act::Clone(Do::Pick(part)));
    }
    let n = ui.out.spots.len();
    ui.field(line, Field::Clone(part), example(k, part), None, 13.0);
    // The example says nothing to whoever cannot see it.
    ui.out.spots[n].label = label.into();
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(now) = &st.cloning else { return };
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(HEAD);
    ui.icon_button(rect(head.right() - 26.0, head.y - 3.0, 30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    head.cut_right(34.0);
    let mut foot = a.cut_bottom(FOOT);
    a.cut_bottom(14.0);
    let mut last = |ui: &mut Ui, label: &str, kind, act| {
        let w = (ui.p.measure(label, 13.0, 600) + 32.0).max(84.0);
        ui.button(foot.cut_right(w), None, label, kind, Act::Clone(act));
        foot.cut_right(6.0);
    };
    let title = |ui: &mut Ui, text: &str| {
        ui.icon_button(rect(head.x - 6.0, head.y - 3.0, 30.0, 30.0), g::BACK, tr("Back"), Act::Clone(Do::Back));
        ui.text(text, rect(head.x + 32.0, head.y, head.w - 32.0, 24.0), 17.0, 600, c.text);
    };
    if let Some(s) = st.cloned_step() {
        let Some(k) = Sort::of(&s.what) else { return };
        title(ui, kind_name(k));
        for (part, label) in fields(k) {
            field(ui, a.cut_top(FIELD), Some(k), part, label);
        }
        if let Does::Run { shell, shown, .. } = s.what {
            // As it was found it may need none, and then neither of them is chosen.
            let all = [(Shell::PowerShell, "PowerShell"), (Shell::Cmd, "cmd")].map(|(to, label)| (label.to_string(), shell == to, Act::Clone(Do::Shell(to))));
            ui.segments(a.cut_top(SHELLS).inset(0.0, 4.0), &all);
            let r = a.cut_top(SHELLS).inset(0.0, 4.0);
            ui.text(tr("In a window of its own"), rect(r.x + 2.0, r.y, r.w - 56.0, r.h), 13.0, 400, c.text);
            ui.toggle(r, 2.0, 12.0, shown, tr("In a window of its own"), Act::Clone(Do::Shown(!shown)));
        }
        for (t, i) in step_notes(&s) {
            ui.para(&t, a.cut_top(NOTE).inset(2.0, 2.0), 12.0, ink(ui, i));
        }
        last(ui, tr("Continue"), Kind::Primary, Do::Back);
        return;
    }
    if now.reads {
        title(ui, tr("What the AI gets to read"));
        ui.para(tr("Only what is ticked, without titles, tabs and recognised secrets, and of each folder only the last part"), a.cut_top(48.0), 12.5, c.dim);
        ui.out.body = Some((a, sent(now).iter().map(|t| ui.p.height(t, 12.0, 400, a.w).ceil() + 8.0).sum()));
        last(ui, tr("Back"), Kind::Primary, Do::Back);
        return;
    }
    ui.text(tr("From what is open"), rect(head.x, head.y, head.w, 24.0), 17.0, 600, c.text);
    field(ui, a.cut_top(FIELD), None, Part::Name, tr("Name"));
    lines(ui, &notices(st, now), &mut a);
    a.cut_top(6.0);
    if now.looking {
        ui.empty(a, g::SEARCH, tr("Looking at what is open…"), "");
        return last(ui, tr("Cancel"), Kind::Quiet, Do::Cancel);
    }
    let ticked = now.items.iter().any(|i| i.on);
    if now.items.is_empty() {
        ui.empty(a, g::LAYERS, tr("Nothing was found"), "");
        if now.typed.is_empty() {
            last(ui, tr("Look again"), Kind::Primary, Do::Again);
        } else {
            last(ui, tr("Everything that is open"), Kind::Primary, Do::All);
        }
    } else {
        ui.out.body = Some((a, list_high(st, now, ui.p.shared(), a.w)));
    }
    if ticked && now.sorting.is_none() {
        last(ui, tr("Save"), Kind::Primary, Do::Save);
    }
    last(ui, tr("Cancel"), Kind::Quiet, Do::Cancel);
    // To the left is what goes out to somebody else.
    if now.sorting.is_some() {
        let w = ui.p.measure(tr("Stop"), 13.0, 600) + 32.0;
        ui.button(foot.cut_left(w.max(84.0)), None, tr("Stop"), Kind::Normal, Act::Clone(Do::Stop));
        foot.cut_left(10.0);
        ui.text(tr("The AI is sorting…"), foot, 12.5, 400, c.dim);
    } else if has_ai(st) && ticked {
        let (glyph, label, act) = if now.before.is_some() { (g::BACK, tr("As before"), Do::Unsorted) } else { (g::SEND, tr("Let the AI sort it"), Do::Sort) };
        let w = (ui.p.measure(label, 13.0, 600) + 50.0).min(foot.w - 40.0);
        let s = ui.button(foot.cut_left(w), Some(glyph), label, Kind::Normal, Act::Clone(act));
        if act == Do::Sort {
            s.tip = Some(tr("Sends what is ticked to the AI, without recognised secrets").into());
        }
        foot.cut_left(4.0);
        ui.icon_button(foot.cut_left(34.0).center(30.0, 30.0), g::SEE, tr("What the AI gets to read"), Act::Clone(Do::Reads));
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(now) = &st.cloning else { return };
    let mut a = ui.p.area();
    if now.open.is_some() {
        return;
    }
    if now.reads {
        for t in sent(now) {
            let h = ui.p.height(&t, 12.0, 400, a.w).ceil();
            ui.para(&t, a.cut_top(h + 8.0), 12.0, c.text);
        }
        return;
    }
    for (i, all) in rows(now, st.clones_into()) {
        let r = a.cut_top(row_high(ui.p.shared(), &all, a.w));
        let free = now.sorting.is_none();
        if free {
            let s = ui.spot(r.inset(0.0, 2.0), &i.step.title(), 12.0, Act::Clone(Do::Tick(i.step.id)));
            // All that is said about it, for whoever cannot see it.
            (s.role, s.detail) = (Role::Toggle(i.on), all.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join(", "));
        }
        let mut q = r.inset(0.0, 6.0);
        let mut side = q.cut_left(LEFT);
        let tick = side.cut_left(32.0).cut_top(20.0).center(18.0, 18.0);
        if i.on {
            ui.p.fill(tick, 5.5, c.accent);
            ui.p.icon(g::CHECK, tick, 11.0, c.on_accent);
        } else {
            ui.p.stroke(tick, 5.5, 1.5, c.faint);
        }
        ui.p.icon(sign(&i.step), side.cut_top(20.0), 15.0, if i.on { c.dim } else { c.faint });
        let pen = q.cut_right(RIGHT);
        if free && Sort::of(&i.step.what).is_some() {
            ui.icon_button(rect(pen.right() - 32.0, pen.y - 3.0, 28.0, 28.0), g::EDIT, tr("Edit"), Act::Clone(Do::Open(i.step.id))).detail = i.step.title();
        }
        lines(ui, &all, &mut q);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clone::tests::hear;
    use crate::render::{answer, evening};
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::edit::TextBox;

    fn spots(st: &State) -> Vec<Spot> {
        let (e, ctx) = (Easel::new(), screen(2000.0));
        let s = size(st, &e.gfx.shared, ctx);
        let mut all = e.draw(st, ctx, s, draw).spots;
        all.extend(e.draw(st, ctx, (s.0 - 2.0 * PAD, 1800.0), body).spots);
        all
    }
    fn has(st: &State, label: &str) -> bool {
        spots(st).iter().any(|s| s.label == label)
    }
    #[test]
    fn nothing_goes_out_without_an_ai_and_a_click() {
        let mut st = state();
        st.cloning = Some(evening());
        assert!(has(&st, "Save") && !has(&st, "Let the AI sort it"), "all of it works without one");
        st.assistant.ready = true;
        st.cfg.assistant.model = "m".into();
        assert!(has(&st, "Let the AI sort it") && has(&st, "What the AI gets to read"));
        st.cloning.as_mut().unwrap().sorting = Some(1);
        assert!(has(&st, "Stop") && !has(&st, "Save") && !has(&st, "Edit"));
        st.cloning.as_mut().unwrap().sorting = None;
        st.cloning.as_mut().unwrap().items.iter_mut().for_each(|i| i.on = false);
        assert!(!has(&st, "Save") && !has(&st, "Let the AI sort it"));
    }
    #[test]
    fn every_word_that_is_kept_is_shown() {
        let mut c = evening();
        let text = |c: &Cloning| rows(c, None).iter().flat_map(|r| r.1.iter().map(|l| l.0.clone())).collect::<Vec<_>>();
        for s in &smooth_core::clone::build(&c.items, "x", &Workspace::default()).steps {
            let port = if let Does::Port { port, .. } = s.what { Some(pair("The pages wait for port", port)) } else { None };
            assert!(text(&c).contains(&port.unwrap_or(s.whole())), "{s:?}");
        }
        let a = answer(&c);
        hear(&mut c, &a).unwrap();
        assert_eq!(text(&c).iter().filter(|t| *t == "Shop" || *t == "Orders").count(), 2, "a group is named once");
    }
    #[test]
    fn a_workspace_with_that_name_gets_more() {
        let mut st = state();
        st.workspaces = serde_json::from_str(crate::views::runs::tests::SAMPLE).unwrap();
        st.cloning = Some(evening());
        assert!(!notices(&st, st.cloning.as_ref().unwrap()).iter().any(|n| n.0.contains("added")));
        st.drafts.insert(Field::Clone(Part::Name), TextBox::new(" shop "));
        assert!(notices(&st, st.cloning.as_ref().unwrap()).iter().any(|n| n.0.contains("added")));
    }
}
