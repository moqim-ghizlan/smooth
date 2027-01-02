//! Right-click menus.
use crate::chat::Do;
use crate::edits::Edit;
use crate::search;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::config::{AtRest, Bar, Calendar, Config, CornerAct, DateShows, Detail, Engine};
use smooth_core::date::minutes;
use smooth_core::i18n::{pair, tr};
use smooth_core::jumps;
use smooth_core::later::When;
use smooth_core::removal::{self, Remove};
use smooth_core::start::Tile;
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};
use smooth_platform::stats::{may_end, Process};
use smooth_platform::util;

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
}
const ROW: f32 = 34.0;
const GAP: f32 = 9.0;
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// And one below it that says more.
const NOTE: char = '\u{1}';
const NOTE_H: f32 = 22.0;
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
pub fn ending(st: &State, p: &Process) -> String {
    tr("End {}?").replace("{}", &st.app_name(&p.exe))
}
/// What can be done with a program from a list of the hungriest: nothing with most of what belongs to Windows.
pub fn program(p: &Process) -> Option<Act> {
    p.exe.contains('\\').then(|| Act::Open(What::Menu(Menu::Program(p.clone()))))
}
fn items(st: &State, ctx: Ctx, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true });
    let says = |glyph, label| Some(Item { glyph, label, act: Act::None, bad: false });
    match m {
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, ctx.monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:");
            let mut v = vec![];
            // Above the rest, as on the taskbar of Windows. The other lines need about 400 pixels.
            let most = (((ctx.h - 480.0) / ROW) as usize).clamp(3, 12);
            for group in jumps::fit(&st.jumps, most, &["New window", tr("New window")]) {
                let glyph = if group.title.is_empty() { g::RIGHT } else { g::CLOCK };
                if !group.title.is_empty() {
                    v.push(i(QUESTION, &group.title, Act::None));
                }
                let act = |j: &jumps::Jump| if j.exe.is_empty() { Act::Document(id.clone(), j.args.clone()) } else { Act::Jump(j.exe.clone(), j.args.clone()) };
                v.extend(group.jumps.iter().map(|j| i(glyph, &j.label, act(j))));
                v.push(None);
            }
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if st.in_tray {
                let (k, on) = (id.clone(), st.cfg.bar.by_tray.contains(id));
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| if on { c.bar.by_tray.retain(|x| *x != k) } else { c.bar.by_tray.push(k.clone()) }));
                v.push(i(if on { g::CHECK } else { NONE }, tr("Open by its tray icon"), act));
            }
            if !game {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            v.push(i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())));
            if st.cfg.bar.icons.contains_key(id) {
                v.push(i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())));
            }
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                // Explorer is also the desktop.
                if !id.eq_ignore_ascii_case(smooth_core::tasks::EXPLORER) {
                    // Somebody may have only one of them in mind.
                    let several = st.files(id).len() > 1;
                    v.push(bad(g::STOP, tr("End task"), if several { Act::Open(What::Menu(Menu::EndApp(id.clone()))) } else { Act::EndTask(id.clone(), None) }));
                }
                // Last, where Windows has it.
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
            }
            v
        }
        Menu::One(id, window) => {
            let mut v = items(st, ctx, &Menu::App(id.clone()));
            for i in v.iter_mut().flatten() {
                if matches!(i.act, Act::EndTask(..) | Act::Open(What::Menu(Menu::EndApp(_)))) {
                    i.act = Act::EndTask(id.clone(), Some(*window));
                }
            }
            if st.windows_on(id, ctx.monitor).len() > 1 {
                v.push(i(g::CLOSE, tr("Close window"), Act::CloseWindow(*window)));
            }
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Launch(id.clone()))];
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            let start = st.start_pins();
            if let Some(f) = st.start_folder().filter(|f| f.apps.contains(id)) {
                v.push(i(g::BACK, tr("Move out of folder"), Act::MoveOut(f.id, id.clone())));
            } else if let Some(next) = start.neighbour(id) {
                // What dragging does, for the keyboard.
                v.extend(start.folders().take(4).map(|f| i(g::FOLDER, &tr("Move to {}").replacen("{}", &f.name, 1), Act::Group(id.clone(), Tile::Folder(f.id)))));
                v.push(i(g::ADD, &tr("New folder with {}").replacen("{}", &st.app_name(next), 1), Act::Group(id.clone(), Tile::App(next.into()))));
            }
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if st.cfg.search.all_apps && !start.contains(id) {
                let (k, hidden) = (id.clone(), st.cfg.search.hidden.contains(id));
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| if hidden { c.search.hidden.retain(|x| *x != k) } else { c.search.hidden.push(k.clone()) }));
                v.push(if hidden { i(g::APPS, tr("Show again"), act) } else { i(g::HIDE, tr("Hide from Start"), act) });
            }
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Letters => vec![],
        Menu::StartFolder(id) => {
            vec![i(g::FOLDER, tr("Open folder"), Act::StartTile(smooth_core::start::Tile::Folder(*id))), i(g::EDIT, tr("Rename"), Act::EditFolder(*id)), i(g::APPS, tr("Ungroup"), Act::Ungroup(*id))]
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::Program(p) => {
            let mut v = vec![i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.exe.clone()))];
            if may_end(p) {
                v.extend([None, bad(g::STOP, tr("End task"), Act::Open(What::Menu(Menu::End(p.clone()))))]);
            }
            v
        }
        Menu::Reset(p) => {
            let (what, keys) = super::settings::reset(*p);
            let does = Act::Set(std::rc::Rc::new(move |c| *c = c.reset(&keys)));
            vec![says(QUESTION, what.into()), says(NOTE, tr("What you pinned, hid or named stays").into()), None, bad(g::RESTART, tr("Reset"), does), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::End(p) => {
            let lost = says(NOTE, tr("What is not saved in it is lost").into());
            vec![says(QUESTION, ending(st, p)), lost, None, bad(g::STOP, tr("End task"), Act::EndProgram(p.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::EndApp(id) => {
            let mut v: Vec<_> = st.files(id).into_iter().map(|exe| says(QUESTION, tr("End {}?").replace("{}", &st.app_name(exe)))).collect();
            v.extend([says(NOTE, tr("What is not saved in it is lost").into()), None, bad(g::STOP, tr("End task"), Act::EndTask(id.clone(), None)), i(g::CLOSE, tr("Cancel"), Act::None)]);
            v
        }
        Menu::File(path) => {
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))];
            // The search finds files that are on no list.
            if st.recent.iter().any(|r| r.1.eq_ignore_ascii_case(path)) {
                v.extend([None, i(g::CLOSE, tr("Remove from the list"), Act::Unlist(path.clone()))]);
            }
            v
        }
        Menu::Bar => {
            let mut v = vec![];
            if st.update.newer().is_some() {
                v = vec![i(g::DOWNLOAD, tr("Update Smooth"), Act::Open(What::Update)), None];
            }
            if !super::bar::opens_quick(st) {
                v.extend([i(g::WIFI[4], tr("Quick settings"), Act::Open(What::Quick(Quick::Main))), None]);
            }
            v.extend([i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General))), i(g::ISLANDS, tr("What is on the bar"), Act::Open(What::Settings(Page::Islands)))]);
            if !st.cfg.modes.list.is_empty() {
                v.push(i(g::LAYERS, tr("Mode"), Act::Open(What::Menu(Menu::Modes))));
            }
            v.push(i(g::TASK_VIEW, tr("Workspaces"), Act::Open(What::Workspaces)));
            // What runs, and may be forgotten about.
            v.extend(st.runs.iter().filter(|l| l.alive()).map(|l| i(NONE, &pair(&l.workspace.name, super::runs::summary(l)), Act::Open(What::Run(l.workspace.id)))));
            if st.commanded().next().is_some() {
                v.push(bad(g::STOP, tr("Stop all that the AI has started"), Act::Chat(crate::chat::Do::HaltAll)));
            }
            v.extend([
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url(smooth_platform::util::system("taskmgr.exe"))),
                i(g::RESTART, tr("Restart Explorer"), Act::RestartExplorer),
                None,
                i(g::CLOSE, tr("Quit"), Act::Quit),
            ]);
            v
        }
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(smooth_core::i18n::AUTO, tr("Auto"))];
            v.extend(smooth_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::Calendar => {
            let line = |of: Calendar| {
                i(if st.cfg.general.calendar == of { g::CHECK } else { NONE }, super::settings::calendar_name(of), Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.calendar = of)))
            };
            Calendar::MAIN.map(line).into()
        }
        Menu::Workspace(name) => {
            let Some(w) = st.workspaces.get(name) else { return vec![] };
            let mut v = vec![];
            if !w.steps.is_empty() {
                v.push(i(g::PLAY, tr("Start"), Act::RunWorkspace(w.id, false)));
            }
            if !w.windows.is_empty() {
                v.push(i(g::TASK_VIEW, tr("Put the windows back"), Act::PutBack(name.clone())));
            }
            v.extend([
                i(g::EDIT, tr("Edit"), Act::Edits(Edit::Open(w.id))),
                i(g::TEXT, tr("Rename"), Act::RenameWorkspace(name.clone())),
                i(g::COPY, tr("Duplicate"), Act::Edits(Edit::Copy(w.id))),
                i(g::FILE, tr("Save…"), Act::SaveWorkspace(w.id)),
                None,
                bad(g::DELETE, tr("Delete"), Act::ForgetWorkspace(name.clone())),
            ]);
            v
        }
        Menu::EndRun(id) => {
            let Some(l) = st.live(*id) else { return vec![] };
            vec![
                says(QUESTION, tr("End {}?").replace("{}", &l.workspace.name)),
                says(NOTE, tr("What is not saved in it is lost").into()),
                None,
                bad(g::STOP, tr("End"), Act::Wish(*id, smooth_core::runs::Wish::Force)),
                i(g::CLOSE, tr("Cancel"), Act::None),
            ]
        }
        Menu::ReplaceWorkspace(name) => {
            vec![
                says(QUESTION, name.clone()),
                says(NOTE, tr("There is one with this name already").into()),
                None,
                bad(g::TASK_VIEW, tr("Replace"), Act::KeepWindows(name.clone())),
                i(g::CLOSE, tr("Cancel"), Act::None),
            ]
        }
        Menu::Corner(at) => {
            let (at, now) = (*at, st.cfg.corners.of(*at));
            let line = |a| i(if a == now { g::CHECK } else { NONE }, super::settings::corner_act(a), Act::Set(std::rc::Rc::new(move |c: &mut Config| *c.corners.of_mut(at) = a)));
            CornerAct::ALL.map(line).into()
        }
        Menu::SecondCalendar => {
            let line = |of: Calendar| {
                i(
                    if st.cfg.general.second_calendar == of { g::CHECK } else { NONE },
                    super::settings::calendar_name(of),
                    Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.second_calendar = of)),
                )
            };
            Calendar::ALL.iter().filter(|of| **of != st.cfg.general.calendar).map(|of| line(*of)).collect()
        }
        Menu::Fonts => {
            let now = st.cfg.look.font.as_str();
            let line = |font: &str, label: &str| {
                let chosen = font.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.look.font = chosen.clone()));
                i(if now.eq_ignore_ascii_case(font) { g::CHECK } else { NONE }, label, act)
            };
            // The one in use comes first, even if it is not installed any more.
            let used = Some(now).filter(|n| !n.is_empty()).map(|n| line(n, n));
            let others = st.fonts.iter().filter(|f| !f.eq_ignore_ascii_case(now)).map(|f| line(f, f));
            [line("", tr("Like Windows"))].into_iter().chain(used).chain([None]).chain(others).collect()
        }
        Menu::Engine => {
            let now = st.cfg.search.engine;
            let line = |e: Engine, label: &str| i(if now == e { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c: &mut Config| c.search.engine = e)));
            Engine::KNOWN.iter().map(|k| line(k.0, k.1)).chain([None, line(Engine::Own, tr("Another one"))]).collect()
        }
        Menu::Model => {
            let now = st.cfg.assistant.model.as_str();
            st.assistant.models.iter().map(|m| i(if m.id == now { g::CHECK } else { NONE }, &m.name, Act::AiModel(m.id.clone()))).collect()
        }
        Menu::ForgetKey(next) => {
            let does = next.map_or(Act::ForgetKey, Act::AiService);
            vec![says(QUESTION, tr("Forget this key?").into()), None, bad(g::DELETE, tr("Forget"), does), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::Chat(id) => {
            let kept = st.chat.all.index.get(*id).is_some_and(|h| h.kept);
            let star = if kept { (g::UNPIN, tr("Unpin")) } else { (g::PIN, tr("Keep")) };
            vec![i(star.0, star.1, Act::Chat(Do::Star(*id))), None, bad(g::DELETE, tr("Delete"), Act::Chat(Do::Forget(*id)))]
        }
        Menu::Words => vec![i(g::COPY, tr("Copy"), Act::Chat(Do::CopyWords)), i(g::CHAT, tr("Ask the AI"), Act::Chat(Do::AskWords))],
        Menu::ForgetChats => {
            vec![says(QUESTION, tr("Delete all conversations?").into()), None, bad(g::DELETE, tr("Delete"), Act::Chat(Do::ForgetAll)), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::System => {
            let tools = ["Installed apps", "Power options", "Event Viewer", "About this PC", "Device Manager", "Network connections", "Disk Management", "Computer Management"];
            let mut v: Vec<_> = tools.into_iter().filter_map(search::tool).map(|(glyph, label, act)| i(glyph, label, act)).collect();
            v.extend([
                i(g::CODE, tr("Terminal"), Act::Terminal(false)),
                i(g::SHIELD, tr("Terminal (Admin)"), Act::Terminal(true)),
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url(util::system("taskmgr.exe"))),
                i(g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
                i(g::FOLDER, tr("File Explorer"), Act::Url(util::files())),
                i(g::SEARCH, tr("Search"), Act::Open(What::Start)),
                i(g::WINDOW, tr("Run"), Act::RunDialog),
                None,
                i(g::POWER, tr("Shut down or sign out"), Act::Open(What::Menu(Menu::Power))),
                i(g::HIDE, tr("Show desktop"), Act::ShowDesktop),
            ]);
            v
        }
        Menu::Screens => {
            let now = st.only().map(|d| &d.key);
            let line = |key: Option<&String>, label: &str| i(if now == key { g::CHECK } else { NONE }, label, Act::Only(key.cloned()));
            [line(None, tr("All screens"))].into_iter().chain(st.choice().iter().map(|d| line(Some(&d.key), &d.name))).collect()
        }
        Menu::Date => {
            let line = |d: DateShows| {
                let act = Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| c.status.date = d));
                i(if st.cfg.status.date == d { g::CHECK } else { NONE }, &super::settings::date_name(st, d), act)
            };
            DateShows::ALL.iter().map(|d| line(*d)).collect()
        }
        Menu::Keyboard => {
            let now = &st.keyboard;
            let mut v: Vec<_> = now.layouts.iter().map(|l| i(if l.id == now.id { g::CHECK } else { NONE }, &l.name, Act::Keyboard(l.id))).collect();
            v.extend([None, i(g::SETTINGS, tr("Language settings"), Act::Url("ms-settings:regionlanguage".into()))]);
            v
        }
        Menu::AtRest => {
            let now = st.cfg.pill.at_rest;
            let line = |(which, label): (AtRest, &str)| i(if now == which { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.pill.at_rest = which)));
            super::settings::at_rest().map(line).into()
        }
        Menu::Desktops => {
            let desks = &st.desks;
            let mut v: Vec<_> = (0..desks.all.len()).map(|n| i(if n == desks.shown { g::CHECK } else { NONE }, &super::bar::desk_name(st, n), Act::Desktop(n))).collect();
            v.extend([None, i(g::ADD, tr("New desktop"), Act::NewDesktop)]);
            if desks.all.len() > 1 {
                v.push(i(g::CLOSE, tr("Close desktop"), Act::CloseDesktop));
            }
            v.extend([i(g::TASK_VIEW, tr("Task View"), Act::TaskView), None, i(g::ISLANDS, tr("What is on the bar"), Act::Open(What::Settings(Page::Islands)))]);
            v
        }
        Menu::Drive => {
            let bar = &st.cfg.bar;
            let line = |to: String, label: &str, now| i(if now { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.drive = to.clone())));
            let shown = bar.drives(&st.stats.disks, |d| d.letter);
            let all = bar.drive == Bar::ALL_DRIVES;
            let mut v: Vec<_> = st.stats.disks.iter().map(|d| line(d.letter.into(), &d.name(), !all && shown.contains(d))).collect();
            v.push(line(Bar::ALL_DRIVES.into(), tr("All together"), all));
            v
        }
        Menu::RecycleBin => {
            vec![i(g::FOLDER, tr("Open"), Act::Url(super::bar::BIN.into())), None, bad(g::DELETE, tr("Empty Recycle Bin"), Act::EmptyRecycleBin)]
        }
        Menu::Adapter => {
            let now = &st.cfg.bar.adapter;
            let line = |id: &str, label: &str| {
                let to = id.to_string();
                i(if now == id { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.adapter = to.clone())))
            };
            std::iter::once(line("", tr("Automatic"))).chain(st.adapters.iter().map(|a| line(&a.id, &a.name))).collect()
        }
        Menu::Card => {
            let now = &st.cfg.bar.card;
            let line = |to: &str, label: &str| {
                let to = to.to_string();
                i(if *now == to { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.card = to.clone())))
            };
            std::iter::once(line("", tr("Automatic"))).chain(st.cards().iter().map(|c| line(c, c))).collect()
        }
        Menu::Limits => {
            let now = st.cfg.ai.detail;
            let line = |(which, label): (Detail, &str)| i(if now == which { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.ai.detail = which)));
            super::settings::details().map(line).into()
        }
        Menu::Power => {
            let mut v = vec![i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)), i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep))];
            if st.can_hibernate {
                v.push(i(g::HIBERNATE, tr("Hibernate"), Act::Session(Session::Hibernate)));
            }
            v.extend([
                i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
                None,
                i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
                i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
            ]);
            v
        }
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone())), i(g::HIDE, tr("Hide this icon"), super::quick::toggle_hidden(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Sender(id, flash, note) => {
            let mut v = vec![];
            if let Some(n) = note.as_ref().filter(|n| super::note::can_wait(n)) {
                let line = |w: When| {
                    let label = match w {
                        When::Hour => tr("In an hour"),
                        When::Evening => tr("This evening"),
                        When::Morning => tr("Tomorrow morning"),
                    };
                    i(g::CLOCK, &format!("{label} · {}", st.clock(minutes(w.at(st.now)))), Act::Later(n.clone(), w))
                };
                v.extend(When::choices(st.now).into_iter().map(line));
                v.push(None);
            }
            v.push(i(if st.cfg.alerts.muted.contains(id) { g::CHECK } else { g::MUTE }, &tr("Keep {} quiet").replace("{}", &st.app_name(id)), Act::Hush(id.clone(), false)));
            if *flash {
                v.push(i(g::HIDE, tr("Ignore when it flashes"), Act::Hush(id.clone(), true)));
            }
            v
        }
        Menu::Modes => {
            let now = st.cfg.mode().map(|m| &m.name);
            let line = |to: Option<&String>, label: &str| i(if now == to { g::CHECK } else { NONE }, label, Act::UseMode(to.cloned()));
            std::iter::once(line(None, tr("Off"))).chain(st.cfg.modes.list.iter().map(|m| line(Some(&m.name), &m.name))).collect()
        }
        Menu::Limit(id) => {
            let now = st.cfg.screen_time.limits.get(id).copied().unwrap_or(0);
            let line = |minutes: u32| {
                let to = id.clone();
                let act = Act::Set(std::rc::Rc::new(move |c| {
                    // None at all is none, see `ScreenTimeCfg::repair`.
                    c.screen_time.limits.insert(to.clone(), minutes);
                }));
                let label = if minutes == 0 { tr("Off").to_string() } else { smooth_core::i18n::span(i64::from(minutes) * 60) };
                i(if now == minutes { g::CHECK } else { NONE }, &label, act)
            };
            let mut all = vec![0, 30, 60, 120, 240];
            // Another one can be written into the file.
            if !all.contains(&now) {
                all.push(now);
                all.sort();
            }
            let mut v = vec![says(QUESTION, pair(tr("Limit per day"), st.app_name(id))), says(NOTE, tr("You are told once. Nothing is closed").into()), None];
            v.extend(all.into_iter().map(line));
            v
        }
        Menu::Series(e, day) => vec![
            says(QUESTION, pair(tr("Delete"), &e.title)),
            None,
            bad(g::DELETE, tr("Only this day"), Act::SeriesDelete(e.clone(), Some(*day))),
            bad(g::DELETE, tr("The whole series"), Act::SeriesDelete(e.clone(), None)),
            i(g::CLOSE, tr("Cancel"), Act::None),
        ],
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.color().is_some() => v.extend(x.color().into_iter().flat_map(|c| [c.css_rgb(), c.css_hsl()]).map(|t| i(g::COPY, &t, Act::Copy(t.clone())))),
                StashKind::Text(_) if x.link().is_some() => v.extend(x.link().map(|l| i(g::GLOBE, tr("Open link"), Act::Url(l.into())))),
                StashKind::Image(p) => {
                    if st.assistant.ready {
                        v.push(i(g::CHAT, tr("Send to chat"), Act::Chat(Do::Take(p.clone()))));
                    }
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()))]);
                    if st.reads == Some(true) {
                        v.push(i(g::TEXT, tr("Copy the text in it"), Act::Words(p.clone())));
                    }
                    v.push(i(g::QR, tr("Read the QR code"), Act::Qr(p.clone())));
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

/// The letters stand in rows, so that they are close to each other.
const LETTER: f32 = 38.0;
const LETTERS: usize = 7;

fn letters(ui: &mut Ui) {
    let mut a = ui.p.area().inset(7.0, 7.0);
    let all = crate::views::start::letters(ui.st);
    for row in all.chunks(LETTERS) {
        let mut line = a.cut_top(LETTER);
        for (l, _) in row {
            let (r, l) = (line.cut_left(LETTER), l.to_string());
            ui.spot(r.inset(1.0, 1.0), &l, 11.0, Act::Letter(l.chars().next().unwrap_or_default()));
            ui.center(&l, r, 14.0, 600, ui.c.text);
        }
    }
}

/// So much of a list without end is seen at once. The half row says that there is more.
const SEEN: f32 = 10.5 * ROW;
fn scrolls(m: &Menu) -> bool {
    matches!(m, Menu::Fonts | Menu::Model)
}
/// The languages are read down one column after the other, so that all of them are seen at once.
fn columns(m: &Menu) -> usize {
    match m {
        Menu::Language => 3,
        _ => 1,
    }
}
fn tall(i: &Option<Item>, row: f32) -> f32 {
    match i {
        None => GAP,
        Some(i) if i.glyph == NOTE => NOTE_H,
        Some(_) => row,
    }
}
fn height(items: &[Option<Item>], row: f32) -> f32 {
    items.iter().map(|i| tall(i, row)).sum()
}
/// Less where a long menu would not fit above the bar otherwise.
fn row_height(ctx: Ctx, items: &[Option<Item>]) -> f32 {
    let rows = items.iter().flatten().count().max(1);
    let room = ctx.h - 90.0 - (items.len() - rows) as f32 * GAP;
    (room / rows as f32).floor().clamp(20.0, ROW)
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    if *m == Menu::Letters {
        let n = crate::views::start::letters(st).len().max(1);
        return (n.min(LETTERS) as f32 * LETTER + 14.0, n.div_ceil(LETTERS) as f32 * LETTER + 14.0);
    }
    let v = items(st, ctx, m);
    let w = v.iter().flatten().map(|i| match i.glyph {
        QUESTION => sh.measure(&i.label, 13.0, 600, None).0 - 28.0,
        NOTE => sh.measure(&i.label, 12.0, 400, None).0 - 28.0,
        _ => sh.measure(&i.label, 13.0, 400, None).0,
    });
    let cols = columns(m);
    let w = w.fold(if cols > 1 { 0.0 } else { 120.0 }, f32::max).min(if matches!(m, Menu::App(_)) { 400.0 } else { 320.0 });
    let first = &v[..v.len().div_ceil(cols)];
    let h = if scrolls(m) { height(&v, ROW).min(SEEN) } else { height(first, row_height(ctx, first)) };
    ((w.ceil() + 54.0) * cols as f32 + 14.0, h + 14.0)
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    if *m == Menu::Letters {
        return letters(ui);
    }
    let mut a = ui.p.area().inset(7.0, 7.0);
    let mut items = items(ui.st, ui.ctx, m);
    if scrolls(m) {
        ui.out.body = Some((a, height(&items, ROW)));
        return;
    }
    let (n, w) = (items.len().div_ceil(columns(m)), a.w / columns(m) as f32);
    let row = row_height(ui.ctx, &items[..n]);
    while !items.is_empty() {
        let rest = items.split_off(n.min(items.len()));
        rows(ui, a.cut_left(w), std::mem::replace(&mut items, rest), row);
    }
}
/// The rows of a menu that scrolls.
pub fn body(ui: &mut Ui, m: &Menu) {
    rows(ui, ui.p.area(), items(ui.st, ui.ctx, m), ROW);
}
fn rows(ui: &mut Ui, mut a: Rect, items: Vec<Option<Item>>, row: f32) {
    let c = ui.c;
    for i in items {
        let r = a.cut_top(tall(&i, row));
        let Some(i) = i else {
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        if i.glyph == NOTE {
            ui.text(&i.label, rect(r.x + 11.0, r.y - 5.0, r.w - 22.0, 18.0), 12.0, 400, c.dim);
            continue;
        }
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        ui.spot(r, &i.label, 11.0, i.act);
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        let place = q.cut_left(16.0);
        if i.glyph != NONE {
            ui.p.icon(i.glyph, place, 14.0, if i.bad { c.bad } else { c.dim });
        }
        q.cut_left(12.0);
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_icon_of_one_window_ends_only_its_program() {
        let mut st = crate::ui::tests::state();
        for (hwnd, pid) in [(10, 100), (11, 200), (12, 200)] {
            st.wins.push(smooth_platform::wins::Win { hwnd, title: "x".into(), aumid: "a".into(), exe: String::new(), pid, minimized: false, monitor: 1 });
            st.owner.insert(hwnd, "a".into());
        }
        let ends = |m| {
            let act = items(&st, crate::ui::tests::screen(1080.0), &m).into_iter().flatten().find(|i| i.label == "End task").map(|i| i.act);
            let Some(Act::EndTask(id, window)) = act else { panic!("no way to end it") };
            st.programs(&id, window)
        };
        assert_eq!(ends(Menu::App("a".into())), [100, 200]);
        assert_eq!((ends(Menu::One("a".into(), 10)), ends(Menu::One("a".into(), 11))), (vec![100], vec![200]));
        assert!(ends(Menu::One("a".into(), 13)).is_empty(), "one that is gone takes no other along");
    }
    #[test]
    fn a_login_code_cannot_be_put_off() {
        use smooth_core::date::Date;
        let mut st = crate::ui::tests::state();
        st.now = Date::new(2027, 1, 2).at(10 * 60);
        let note = |title: &str, body: &str| smooth_platform::notify::Note {
            id: 7,
            app: "Mail".into(),
            aumid: "mail".into(),
            title: title.into(),
            body: body.into(),
            at: 0,
            face: None,
            click: None,
            source: None,
            tray: None,
            asks: false,
        };
        let all = |st: &State, n| {
            let Some(Act::Open(What::Menu(m))) = crate::views::note::about(st, &n, false) else { panic!("no menu") };
            items(st, crate::ui::tests::screen(1080.0), &m).into_iter().flatten().filter(|i| matches!(i.act, Act::Later(..))).map(|i| i.label).collect::<Vec<_>>()
        };
        assert_eq!(all(&st, note("Anna", "Dinner?")), ["In an hour · 11:00", "This evening · 19:00", "Tomorrow morning · 9:00"]);
        assert!(all(&st, note("Bank", "Your code is 482913")).is_empty());
        assert!(all(&st, note("", "")).is_empty());
        st.now += 9 * 3600;
        assert_eq!(all(&st, note("Anna", "Dinner?")).len(), 2);
    }
    #[test]
    fn a_limit_of_ones_own_is_among_the_others() {
        let mut st = crate::ui::tests::state();
        let chosen = |st: &State| {
            let all: Vec<_> = items(st, crate::ui::tests::screen(1080.0), &Menu::Limit("a".into())).into_iter().flatten().filter(|i| matches!(i.act, Act::Set(_))).collect();
            (all.len(), all.iter().find(|i| i.glyph == g::CHECK).map(|i| i.label.clone()))
        };
        assert_eq!(chosen(&st), (5, Some("Off".into())));
        st.cfg.screen_time.limits.insert("a".into(), 60);
        assert_eq!(chosen(&st), (5, Some("1h 0m".into())));
        st.cfg.screen_time.limits.insert("a".into(), 45);
        assert_eq!(chosen(&st), (6, Some("45m".into())));
    }
    #[test]
    fn several_programs_under_one_icon_are_named_before_they_end() {
        let mut st = crate::ui::tests::state();
        for (hwnd, pid, exe) in [(10, 100, r"C:\Chat\Chat.exe"), (11, 101, r"c:\chat\chat.exe"), (12, 200, r"C:\Orca\Orca.exe")] {
            st.wins.push(smooth_platform::wins::Win { hwnd, title: "x".into(), aumid: "a".into(), exe: exe.into(), pid, minimized: false, monitor: 1 });
            st.owner.insert(hwnd, "a".into());
        }
        let all = |st: &State, m| items(st, crate::ui::tests::screen(1080.0), &m).into_iter().flatten().map(|i| (i.label, i.act)).collect::<Vec<_>>();
        let end = |st: &State, m| all(st, m).into_iter().find(|i| i.0 == "End task").map(|i| i.1).expect("a way to end it");
        assert!(matches!(end(&st, Menu::App("a".into())), Act::Open(What::Menu(Menu::EndApp(id))) if id == "a"));
        let asked = all(&st, Menu::EndApp("a".into()));
        assert_eq!(asked[..2].iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["End Chat?", "End Orca?"]);
        assert!(matches!(end(&st, Menu::EndApp("a".into())), Act::EndTask(_, None)));
        assert!(matches!(end(&st, Menu::One("a".into(), 12)), Act::EndTask(_, Some(12))), "the icon of one window means that window");
        st.owner.insert(12, "b".into());
        assert!(matches!(end(&st, Menu::App("a".into())), Act::EndTask(_, None)), "one program in two windows needs no question");
    }
    #[test]
    fn the_typeface_in_use_comes_first_and_only_once() {
        let mut st = crate::ui::tests::state();
        st.fonts = ["Arial", "Consolas", "Georgia"].map(String::from).into();
        let mut list = |font: &str| {
            st.cfg.look.font = font.into();
            let all = items(&st, crate::ui::tests::screen(1080.0), &Menu::Fonts);
            let chosen: Vec<_> = all.iter().flatten().filter(|i| i.glyph == g::CHECK).map(|i| i.label.clone()).collect();
            (chosen, all.into_iter().flatten().skip(1).map(|i| i.label).collect::<Vec<_>>())
        };
        assert_eq!(list(""), (vec!["Like Windows".into()], vec!["Arial".into(), "Consolas".into(), "Georgia".into()]));
        assert_eq!(list("georgia"), (vec!["georgia".into()], vec!["georgia".into(), "Arial".into(), "Consolas".into()]));
        assert_eq!(list("Gone").1.len(), 4, "one that is not there any more can be seen and left");
    }
}
