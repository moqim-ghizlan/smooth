//! A workspace on its way: each step with what has become of it. And before its first time: all that it would start.
use crate::runs::{problem, why, LINES};
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::color::{Color, Palette};
use smooth_core::i18n::{pair, tr};
use smooth_core::rect;
use smooth_core::runs::{Live, Stage, State as Stands, Wish};
use smooth_core::steps::{Problem, Step, What as Does};

const W: f32 = 460.0;
const PAD: f32 = 20.0;
const HEAD: f32 = 52.0;
const ROW: f32 = 50.0;
const FOOT: f32 = 38.0;
const LINE: f32 = 16.0;
const OUTPUT: f32 = LINES as f32 * LINE + 26.0;
/// A file of this size is worth a word.
const LARGE: u64 = 100 << 20;
/// What is said above the steps that somebody has to read.
const ASKS: f32 = 40.0;

/// An AI has proposed it. What runs once more would have to be asked for once more.
fn command(id: u64) -> bool {
    smooth_core::ai::commands::whose(id).is_some()
}
/// What kind of step it is.
pub fn sign(s: &Step) -> char {
    match &s.what {
        Does::App { .. } => g::WINDOW,
        Does::Run { .. } => g::CODE,
        Does::Pages { .. } => g::GLOBE,
        Does::Port { .. } => g::NETWORK,
        Does::Pause { .. } => g::CLOCK,
        Does::Other(_) => g::INFO,
    }
}
/// Where a step stands, in words, and whether that is good or bad.
fn stands(c: &Palette, s: &Stage) -> (String, Color) {
    if s.resists {
        return (tr("It does not stop").into(), c.warn);
    }
    if s.closing {
        return (tr("Waiting for your answer").into(), c.warn);
    }
    match &s.state {
        Stands::Waiting => (tr("Waiting").into(), c.faint),
        Stands::Starting if s.late => (tr("Taking longer than usual. Still waiting").into(), c.warn),
        Stands::Starting => (tr("Starting…").into(), c.text),
        Stands::Running => (tr("Running").into(), c.good),
        Stands::Done | Stands::Sent => (tr("Finished").into(), c.good),
        Stands::Skipped => (tr("Skipped").into(), c.faint),
        Stands::Stopping => (tr("Stopping…").into(), c.text),
        Stands::Stopped => (tr("Stopped").into(), c.dim),
        Stands::Failed(w) => (why(w), c.bad),
    }
}
/// The whole of it in a few words.
pub fn summary(l: &Live) -> String {
    let (n, all) = l.through();
    if l.resists() {
        tr("It does not stop").into()
    } else if l.stages.iter().any(|s| s.state == Stands::Stopping) {
        tr("Stopping…").into()
    } else if l.starting() {
        format!("{} {n}/{all}", tr("Starting…"))
    } else if l.failed().is_some() {
        tr("That did not work").into()
    } else if l.alive() {
        tr("Running").into()
    } else {
        tr("Finished").into()
    }
}

fn height(st: &State, l: &Live) -> f32 {
    l.stages.len() as f32 * ROW + if st.output.is_some() { OUTPUT } else { 0.0 }
}
pub fn size(st: &State, ctx: Ctx, id: u64) -> (f32, f32) {
    let list = st.live(id).map_or(0.0, |l| height(st, l));
    (W, (PAD + HEAD + list + 14.0 + FOOT + PAD).min(ctx.h - 24.0))
}
pub fn draw(ui: &mut Ui, id: u64) {
    let (st, c) = (ui.st, ui.c);
    let Some(l) = st.live(id) else { return };
    let mut a = ui.p.area().inset(PAD, PAD);
    let head = a.cut_top(HEAD);
    ui.icon_button(rect(head.right() - 26.0, head.y - 3.0, 30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(&l.workspace.name, rect(head.x, head.y, head.w - 34.0, 24.0), 17.0, 600, c.text);
    ui.text(&summary(l), rect(head.x, head.y + 25.0, head.w - 34.0, 18.0), 12.5, 400, c.dim);
    let mut foot = a.cut_bottom(FOOT);
    a.cut_bottom(14.0);
    ui.out.body = Some((a, height(st, l)));
    let mut last = |label: &str, kind, act| {
        let w = (ui.p.measure(label, 13.0, 600) + 32.0).max(84.0);
        ui.button(foot.cut_right(w), None, label, kind, act);
        foot.cut_right(6.0);
    };
    if l.resists() {
        last(tr("End"), Kind::Primary, Act::Open(What::Menu(Menu::EndRun(id))));
    } else if l.alive() {
        last(tr("Stop"), Kind::Primary, Act::Wish(id, Wish::Stop));
    } else if !command(id) {
        last(tr("Start"), Kind::Primary, Act::RunWorkspace(id, true));
    }
    if l.stages.iter().any(|s| s.window.is_some()) {
        last(tr("Close everything"), Kind::Normal, Act::Wish(id, Wish::Close));
    }
}
pub fn body(ui: &mut Ui, id: u64) {
    let (st, c) = (ui.st, ui.c);
    let Some(l) = st.live(id) else { return };
    let mut a = ui.p.area();
    for (s, g) in l.workspace.steps.iter().zip(&l.stages) {
        let r = a.cut_top(ROW).inset(0.0, 2.0);
        let (said, ink) = stands(&c, g);
        let mut q = r;
        ui.p.icon(sign(s), q.cut_left(30.0), 16.0, if g.state == Stands::Waiting { c.faint } else { c.dim });
        q.cut_left(8.0);
        let title = s.title();
        // The buttons of a step, from the right.
        let mut tool = |ui: &mut Ui, glyph, label: &str, act| {
            ui.icon_button(q.cut_right(30.0).center(30.0, 30.0), glyph, label, act).detail = title.clone();
        };
        let run = matches!(s.what, Does::Run { .. });
        if g.program.is_some() {
            if g.state != Stands::Stopping || g.resists {
                tool(ui, g::STOP, tr("Stop"), Act::Wish(id, Wish::StopOne(s.id)));
                if s.what.lasts() && !command(id) {
                    tool(ui, g::RESTART, tr("Restart"), Act::Wish(id, Wish::Again(s.id)));
                }
            }
        } else if matches!(g.state, Stands::Failed(_) | Stands::Stopped) && !command(id) {
            tool(ui, g::RESTART, tr("Try again"), Act::Wish(id, Wish::Again(s.id)));
        }
        if l.skippable(s.id) {
            tool(ui, g::NEXT, tr("Skip"), Act::Wish(id, Wish::Skip(s.id)));
        }
        if run && g.turn > 0 && !matches!(s.what, Does::Run { shown: true, .. }) {
            tool(ui, g::TEXT, tr("Show output"), Act::Written(id, s.id));
        }
        q.cut_right(6.0);
        ui.text(&title, rect(q.x, q.y + 5.0, q.w, 19.0), 13.5, 400, if g.state == Stands::Waiting { c.dim } else { c.text });
        ui.text(&said, rect(q.x, q.y + 25.0, q.w, 16.0), 11.5, 400, ink);
        if let Some(o) = st.output.as_ref().filter(|o| (o.id, o.step) == (id, s.id)) {
            let b = a.cut_top(OUTPUT).inset(0.0, 3.0);
            ui.plate(b, 12.0, c.well);
            let mut t = b.inset(10.0, 8.0);
            let none = [tr("Nothing here yet")];
            let lines: Vec<&str> = if o.text.trim().is_empty() { none.into() } else { o.text.lines().collect() };
            for line in lines {
                ui.text(line, t.cut_top(LINE), 11.5, 400, c.dim);
            }
            if o.size > LARGE {
                let size = bytes(o.size);
                let w = ui.p.measure(&size, 11.5, 600) + 14.0;
                let at = rect(b.right() - w - 6.0, b.bottom() - 24.0, w, 18.0);
                ui.p.fill(at, 9.0, c.solid);
                ui.center(&size, at, 11.5, 600, c.warn);
            }
        }
    }
}

/// What is said about a step that has yet to be allowed: its words, and those about it in another colour.
fn facts(r: &Review, s: &Step) -> Vec<(String, Ink)> {
    let w = &r.workspace;
    let mut out = vec![];
    if s.title() != s.whole() {
        out.push((s.title(), Ink::Name));
    }
    out.push((s.whole(), Ink::Text));
    if matches!(s.what, Does::App { .. } | Does::Run { .. }) {
        out.extend(Some(w.folder_of(s)).filter(|f| !f.is_empty()).map(|f| (pair(tr("Folder"), smooth_core::steps::plainly(&f)), Ink::Dim)));
    }
    if w.secrets().contains(&s.id) {
        out.push((tr("There may be a password in it").into(), Ink::Warn));
    }
    out.extend(r.problems.iter().filter(|p| p.0 == s.id).map(|p| (problem(&p.1), Ink::Bad)));
    out
}
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Name,
    Text,
    Dim,
    Warn,
    Bad,
}
impl Ink {
    fn font(self) -> (f32, u16) {
        match self {
            Ink::Name => (13.0, 600),
            Ink::Text => (13.0, 400),
            _ => (12.0, 400),
        }
    }
}
const IN: f32 = 38.0;
fn high(sh: &Shared, r: &Review, s: &Step) -> f32 {
    facts(r, s).iter().map(|(t, i)| sh.measure(t, i.font().0, i.font().1, Some(W - 2.0 * PAD - IN)).1.ceil() + 3.0).sum::<f32>() + 13.0
}
fn all_high(sh: &Shared, r: &Review) -> f32 {
    r.workspace.steps.iter().map(|s| high(sh, r, s)).sum()
}
pub fn review_size(st: &State, sh: &Shared, ctx: Ctx) -> (f32, f32) {
    let list = st.review.as_ref().map_or(0.0, |r| all_high(sh, r));
    (W, (PAD + 30.0 + ASKS + list + 14.0 + FOOT + PAD).min(ctx.h - 24.0))
}
pub fn review(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(r) = &st.review else { return };
    let mut a = ui.p.area().inset(PAD, PAD);
    let head = a.cut_top(30.0);
    ui.icon_button(rect(head.right() - 26.0, head.y - 3.0, 30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(&r.workspace.name, rect(head.x, head.y, head.w - 34.0, 24.0), 17.0, 600, c.text);
    let says = if r.accepted { tr("That did not work") } else { tr("Read all of it first: it can do anything you can do on this computer") };
    ui.para(says, a.cut_top(ASKS), 12.5, if r.accepted { c.bad } else { c.warn });
    let mut foot = a.cut_bottom(FOOT);
    a.cut_bottom(14.0);
    ui.out.body = Some((a, all_high(ui.p.shared(), r)));
    let mut last = |label: &str, kind, act| {
        let w = (ui.p.measure(label, 13.0, 600) + 32.0).max(84.0);
        ui.button(foot.cut_right(w), None, label, kind, act);
        foot.cut_right(6.0);
    };
    // What cannot be read cannot be allowed.
    let clear = !r.problems.iter().any(|p| matches!(p.1, Problem::Unknown | Problem::Hidden));
    if r.accepted {
        last(tr("Try again"), Kind::Primary, Act::RunWorkspace(r.workspace.id, true));
        last(tr("Edit"), Kind::Normal, Act::Edits(crate::edits::Edit::Open(r.workspace.id)));
    } else if clear {
        last(tr("Allow"), Kind::Primary, Act::AllowWorkspace);
    }
    last(tr("Cancel"), Kind::Quiet, Act::Close);
}
pub fn review_body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(r) = &st.review else { return };
    let mut a = ui.p.area();
    for s in &r.workspace.steps {
        let mut q = a.cut_top(high(ui.p.shared(), r, s));
        ui.p.icon(sign(s), q.cut_left(28.0).cut_top(20.0), 15.0, c.dim);
        q.cut_left(IN - 28.0);
        for (t, i) in facts(r, s) {
            let (size, weight) = i.font();
            let h = ui.p.height(&t, size, weight, q.w);
            let at = q.cut_top(h + 3.0);
            match i {
                Ink::Name => ui.text(&t, at, size, weight, c.text),
                _ => drop(ui.para(
                    &t,
                    at,
                    size,
                    if i == Ink::Text {
                        c.text
                    } else if i == Ink::Dim {
                        c.dim
                    } else if i == Ink::Warn {
                        c.warn
                    } else {
                        c.bad
                    },
                )),
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::runs::{News, Program, Why};

    fn shop() -> State {
        let mut st = state();
        st.workspaces = serde_json::from_str(SAMPLE).unwrap();
        st.runs = vec![Live::begin(st.workspaces.by_id(1).unwrap().clone()).0];
        st
    }
    pub const SAMPLE: &str = r#"[{"id":1,"name":"Shop","folder":"C:\\Shop","steps":[
        {"do":"run","line":"npm run dev","lasts":true,"name":"Site"},{"do":"port","port":5173},{"do":"pages","browser":"chrome","urls":["localhost:5173"]}]}]"#;
    fn labels(st: &State) -> Vec<String> {
        let (s, ctx) = (Easel::new(), screen(900.0));
        let size = size(st, ctx, 1);
        let mut all: Vec<String> = s.draw(st, ctx, size, |ui| draw(ui, 1)).spots.into_iter().map(|s| s.label).collect();
        all.extend(s.draw(st, ctx, (size.0 - 2.0 * PAD, 400.0), |ui| body(ui, 1)).spots.into_iter().map(|s| s.label));
        all
    }
    #[test]
    fn only_what_makes_sense_can_be_clicked() {
        let mut st = shop();
        let hear = |st: &mut State, step, news| drop(st.runs[0].heard(step, 1, news));
        hear(&mut st, 1, News::Started(Program { pid: 1, since: 1 }));
        hear(&mut st, 1, News::Ready);
        assert_eq!(labels(&st), ["Close", "Stop", "Stop", "Restart", "Show output", "Skip"]);
        hear(&mut st, 2, News::Failed(Why::NoAnswer(5173)));
        assert_eq!(labels(&st), ["Close", "Stop", "Stop", "Restart", "Show output", "Skip"], "the server may only be slow");
        st.runs[0].heard(2, 2, News::Failed(Why::Taken(5173, String::new())));
        assert_eq!(labels(&st), ["Close", "Stop", "Stop", "Restart", "Show output", "Try again", "Skip"]);
        st.runs[0].asked(Wish::Stop);
        hear(&mut st, 1, News::Resists);
        assert_eq!(labels(&st)[..3], ["Close", "End", "Stop"], "only now there is a way to force it");
        hear(&mut st, 1, News::Gone);
        assert!(labels(&st).contains(&"Start".to_string()));
    }
    #[test]
    fn what_cannot_be_read_cannot_be_allowed() {
        let mut st = shop();
        let (s, ctx) = (Easel::new(), screen(900.0));
        let w = st.workspaces.by_id(1).unwrap().clone();
        let buttons = |st: &State| s.draw(st, ctx, review_size(st, &s.gfx.shared, ctx), review).spots.into_iter().map(|s| s.label).collect::<Vec<_>>();
        st.review = Some(Review { workspace: w.clone(), problems: vec![], accepted: false });
        assert_eq!(buttons(&st), ["Close", "Allow", "Cancel"]);
        st.review = Some(Review { workspace: w.clone(), problems: vec![(1, Problem::Hidden)], accepted: false });
        assert_eq!(buttons(&st), ["Close", "Cancel"]);
        st.review = Some(Review { workspace: w, problems: vec![(1, Problem::Folder("C:\\Shop".into()))], accepted: true });
        assert_eq!(buttons(&st), ["Close", "Try again", "Edit", "Cancel"]);
    }
}
