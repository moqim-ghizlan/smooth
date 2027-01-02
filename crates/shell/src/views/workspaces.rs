//! The list of those that were kept, and the field that gives a name to the windows as they are now.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::rect;

const W: f32 = 400.0;
const PAD: f32 = 20.0;
const HEAD: f32 = 42.0;
const ROW: f32 = 46.0;
const FIELD: f32 = 38.0;
/// What is said instead of the list while there is none.
const NONE: f32 = 116.0;
/// So many apps are shown next to a name.
const APPS: usize = 5;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.workspaces.iter().count();
    let list = if n == 0 { NONE } else { n as f32 * ROW };
    (W, (PAD + HEAD + list + 12.0 + FIELD + PAD).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let head = a.cut_top(HEAD);
    ui.icon_button(rect(head.right() - 26.0, head.y - 3.0, 30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(tr("Workspaces"), rect(head.x, head.y, head.w - 34.0, 24.0), 17.0, 600, c.text);
    ui.field(a.cut_bottom(FIELD), Field::Workspace, if st.renames.is_some() { tr("Rename") } else { tr("Name for the open windows") }, Some(g::ADD), 13.0);
    a.cut_bottom(12.0);
    if st.workspaces.is_empty() {
        ui.empty(a, g::TASK_VIEW, tr("Nothing here yet"), tr("Arrange your windows, then give them a name"));
    } else {
        ui.out.body = Some((a, st.workspaces.iter().count() as f32 * ROW));
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for w in st.workspaces.iter() {
        let r = a.cut_top(ROW).inset(0.0, 2.0);
        let menu = || Act::Open(What::Menu(Menu::Workspace(w.name.clone())));
        let s = ui.spot(r, &w.name, 12.0, Act::PutBack(w.name.clone()));
        (s.alt, s.detail) = (menu(), tr("Put the windows back").into());
        s.tip = Some(tr("Put the windows back").into());
        let mut q = r.inset(8.0, 0.0);
        ui.icon_button(q.cut_right(30.0).center(30.0, 30.0), g::MORE, tr("Menu"), menu());
        q.cut_right(8.0);
        let mut apps: Vec<&str> = vec![];
        for p in &w.windows {
            if !apps.contains(&p.app.as_str()) {
                apps.push(&p.app);
            }
        }
        for id in apps.into_iter().take(APPS).collect::<Vec<_>>().into_iter().rev() {
            ui.picture(&IconRef::App(id.into()), q.cut_right(20.0).center(20.0, 20.0));
            q.cut_right(6.0);
        }
        ui.text(&w.name, q, 13.5, 400, c.text);
    }
}
