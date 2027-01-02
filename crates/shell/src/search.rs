//! What typing in Start finds.
use crate::state::*;
use crate::ui::g;
use smooth_core::date::{minutes, Date};
use smooth_core::i18n::{pair, tr};
use smooth_core::removal::Remove;
use smooth_core::{bookmarks, calc, quickadd, search};
use smooth_platform::apps::App;

/// Pages of Windows settings and tools people look for: the name, what they might type instead, separated by commas, and
/// what to open. Without a colon in it that is a file in the folder of the system.
const PAGES: &[(&str, &str, &str, char)] = &[
    ("Display", "screen resolution, scaling, refresh rate", "ms-settings:display", g::SCREEN),
    ("Sound", "speakers, microphone, headphones", "ms-settings:sound", g::SPEAKER),
    ("Volume mixer", "", "ms-settings:apps-volume", g::SPEAKER),
    ("Bluetooth and devices", "", "ms-settings:bluetooth", g::BLUETOOTH),
    ("Wi-Fi", "", "ms-settings:network-wifi", g::WIFI[4]),
    ("Network and internet", "Ethernet, proxy, IP address", "ms-settings:network", g::NETWORK),
    ("VPN", "", "ms-settings:network-vpn", g::SHIELD),
    ("Wallpaper", "desktop background", "ms-settings:personalization-background", g::PICTURE),
    ("Colours", "dark mode, light mode, accent color", "ms-settings:personalization-colors", g::BRUSH),
    ("Lock screen", "", "ms-settings:lockscreen", g::LOCK),
    ("Fonts", "", "ms-settings:fonts", g::TEXT),
    ("Installed apps", "uninstall a program, add or remove programs", "ms-settings:appsfeatures", g::APPS),
    ("Default apps", "default browser, file types", "ms-settings:defaultapps", g::APPS),
    ("Startup apps", "", "ms-settings:startupapps", g::APPS),
    ("Optional features", "", "ms-settings:optionalfeatures", g::ADD),
    ("Windows Update", "check for updates", "ms-settings:windowsupdate", g::RESTART),
    ("Recovery", "reset this PC, advanced startup", "ms-settings:recovery", g::RESTART),
    ("Power and sleep", "battery, screen timeout", "ms-settings:powersleep", g::POWER),
    ("Storage", "free up space, temporary files", "ms-settings:storagesense", g::DISK),
    ("Mouse", "", "ms-settings:mousetouchpad", g::SETTINGS),
    ("Touchpad", "", "ms-settings:devices-touchpad", g::SETTINGS),
    ("Keyboard", "on-screen keyboard, sticky keys", "ms-settings:easeofaccess-keyboard", g::KEYBOARD),
    ("Language and region", "add a language, keyboard layout", "ms-settings:regionlanguage", g::GLOBE),
    ("Date and time", "time zone", "ms-settings:dateandtime", g::CLOCK),
    ("Printers and scanners", "", "ms-settings:printers", g::FILE),
    ("Accounts", "", "ms-settings:yourinfo", g::PERSON),
    ("Sign-in options", "password, PIN, fingerprint", "ms-settings:signinoptions", g::KEY),
    ("Privacy and security", "camera, location, permissions", "ms-settings:privacy", g::SHIELD),
    ("Windows Security", "antivirus, firewall, virus scan", "windowsdefender:", g::SHIELD),
    ("Device encryption", "BitLocker", "ms-settings:deviceencryption", g::LOCK),
    ("Notifications", "do not disturb", "ms-settings:notifications", g::BELL),
    ("Accessibility", "text size, magnifier, animation effects, contrast", "ms-settings:easeofaccess", g::ACCESS),
    ("Night light", "", "ms-settings:nightlight", g::NIGHT),
    ("Taskbar", "", "ms-settings:taskbar", g::APPS),
    ("About this PC", "computer name, Windows version, system information", "ms-settings:about", g::INFO),
    ("Device Manager", "drivers", "devmgmt.msc", g::CPU),
    ("Computer Management", "", "compmgmt.msc", g::SCREEN),
    ("Disk Management", "partitions, drive letters", "diskmgmt.msc", g::DISK),
    ("Services", "", "services.msc", g::SETTINGS),
    ("Windows features", "turn Windows features on or off", "OptionalFeatures.exe", g::ADD),
    ("Event Viewer", "", "eventvwr.msc", g::TODO),
    ("Task Scheduler", "", "taskschd.msc", g::TIMER),
    ("Advanced system settings", "environment variables, virtual memory", "SystemPropertiesAdvanced.exe", g::SETTINGS),
    ("Create a restore point", "System Restore", "SystemPropertiesProtection.exe", g::RESTART),
    ("Control Panel", "", "control.exe", g::SETTINGS),
    ("Network connections", "", "shell:::{7007ACC7-3202-11D1-AAD2-00805FC1270E}", g::NETWORK),
    ("Power options", "power plan", "shell:::{025A5937-A6BE-4686-A844-36FE4BEC8B6D}", g::BOLT),
    ("Credential Manager", "saved passwords", "shell:::{1206F5F1-0569-412C-8FEC-3204630DFB70}", g::KEY),
];

/// One of them by its name, if this Windows has it.
pub fn tool(name: &str) -> Option<(char, &'static str, Act)> {
    let (name, _, to, glyph) = PAGES.iter().find(|p| p.0 == name)?;
    let to = if to.contains(':') { to.to_string() } else { Some(smooth_platform::util::system(to)).filter(|p| std::path::Path::new(p).exists())? };
    Some((*glyph, tr(name), Act::Url(to)))
}

fn hit(title: &str, sub: &str, icon: IconRef, kind: &'static str, act: Act, score: i32) -> Hit {
    Hit { title: title.into(), sub: sub.into(), icon, act, kind, more: vec![], score }
}

fn app_hit(st: &State, app: &App, score: i32) -> Hit {
    let id = app.id.as_str();
    let game = id.starts_with("steam:");
    let mut h = hit(&app.name, "", IconRef::App(id.into()), if game { tr("Game") } else { tr("App") }, Act::Launch(id.into()), score);
    h.more = app_actions(st, id, Some(app)).concat();
    h
}
/// Where the program of an app is.
pub fn place(st: &State, id: &str) -> Option<(char, &'static str, Act)> {
    app_place(id, st.app(st.profile(id).map_or(id, |p| &p.app)))
}
fn app_place(id: &str, a: Option<&App>) -> Option<(char, &'static str, Act)> {
    let act = match a {
        // A pinned program goes by its path.
        None if id.contains(":\\") => Act::Reveal(id.into()),
        Some(a) if a.target.contains(":\\") => Act::Reveal(a.target.clone()),
        Some(a) if !a.place.is_empty() => Act::Url(a.place.clone()),
        _ => return None,
    };
    Some((g::FOLDER, tr("Open file location"), act))
}
/// What else can be done with an app: to run it, to have it at hand, to be rid of it.
pub fn with_app(st: &State, id: &str) -> [Vec<(char, &'static str, Act)>; 3] {
    app_actions(st, id, st.app(id))
}
fn app_actions(st: &State, id: &str, app: Option<&App>) -> [Vec<(char, &'static str, Act)>; 3] {
    let mut run = vec![];
    if !id.starts_with("steam:") {
        run.push((g::SHIELD, tr("Run as administrator"), Act::Admin(id.into())));
    }
    run.extend(app_place(id, app));
    if let Some((family, _)) = id.split_once('!') {
        run.push((g::SETTINGS, tr("App settings"), Act::Url(format!("ms-settings:appsfeatures-app?{family}"))));
    }
    let mut v = vec![];
    let pinned = st.pins().iter().any(|p| p == id);
    let start = st.cfg.bar.start_pins.as_ref().map_or(pinned, |pins| pins.contains(id));
    // One that is hidden from the bar is not there, pinned or not.
    let bar = pinned && !st.cfg.bar.hidden_apps.iter().any(|h| h == id);
    v.push(if start { (g::UNPIN, tr("Unpin from Start"), Act::StartPin(id.into(), false)) } else { (g::PIN, tr("Pin to Start"), Act::StartPin(id.into(), true)) });
    v.push(if bar { (g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.into())) } else { (g::PIN, tr("Pin to the bar"), Act::Pin(id.into())) });
    let gone = match app.map_or(&Remove::No, |a| &a.remove) {
        Remove::No => vec![],
        // Steam asks by itself, and the list of Windows has a button of its own.
        Remove::Steam(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Uninstall(id.into()))],
        Remove::List => vec![(g::DELETE, tr("Uninstall…"), Act::Url("ms-settings:appsfeatures".into()))],
        Remove::Package(_) | Remove::Entry(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Open(What::Menu(Menu::Uninstall(id.into()))))],
    };
    [run, v, gone]
}
/// After something was pinned or unpinned, with the results still on the screen.
pub fn pins_changed(st: &mut State) {
    let more: Vec<_> = st.results.iter().map(|h| if let Act::Launch(id) = &h.act { Some(with_app(st, id).concat()) } else { None }).collect();
    for (h, more) in st.results.iter_mut().zip(more) {
        h.more = more.unwrap_or(std::mem::take(&mut h.more));
    }
}
pub fn file_hit(f: &smooth_platform::files::Hit) -> Hit {
    let dir = std::path::Path::new(&f.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut h = hit(&f.name, &dir, IconRef::File(f.path.clone()), if f.folder { tr("Folder") } else { tr("File") }, Act::Url(f.path.clone()), 60);
    h.more = vec![(g::FOLDER, tr("Show in folder"), Act::Reveal(f.path.clone())), (g::COPY, tr("Copy the path"), Act::Copy(f.path.clone()))];
    h
}

/// Offers to note down what was typed. With a time it is hardly ever the name of a program. With only a day it can be one,
/// or a film, so that comes below all that was found.
fn jot(st: &State, q: &str, e: quickadd::Entry) -> Hit {
    let (todo, event) = (tr("Add a to-do"), tr("Add to the calendar"));
    let event_only = e.minutes.is_some() || e.repeat.is_some();
    let (glyph, kind) = if event_only { (g::CALENDAR, event) } else { (g::TODO, todo) };
    let score = if e.minutes.is_some() { 900 } else { 50 };
    let mut h = hit(&e.title, &st.first_time(&e), IconRef::Glyph(glyph), kind, Act::Jot(q.into(), true), score);
    if !event_only {
        h.more = vec![(g::CALENDAR, event, Act::Jot(q.into(), false))];
    }
    h
}
/// What is planned under that name from now on, the next ones first.
fn planned(st: &State, q: &str) -> Vec<Hit> {
    const MOST: usize = 5;
    if q.chars().count() < 3 {
        return vec![];
    }
    let today = st.today();
    let events = st.events.iter().filter(|e| e.end.max(e.start + 1) > st.now).map(|e| (e.start, e.all_day, e.title.as_str()));
    let own = st.own_times().map(|(start, _, e)| (start, e.is_all_day(), e.title.as_str())).filter(|e| if e.1 { Date::of(e.0) >= today } else { e.0 >= st.now });
    let todos = st.todos.iter().filter(|t| !t.done && st.cfg.home.todo).map(|t| (t.day.max(today).at(0), None, t.text.as_str()));
    let all = events.chain(own).map(|(start, all_day, title)| (start, Some(all_day), title)).chain(todos);
    // Exactly, and more than letters here and there, as with the titles of windows.
    let mut all: Vec<_> = all.filter_map(|(start, all_day, title)| Some((start, all_day, title, search::score_exact(q, title).filter(|s| *s > 100)?))).collect();
    all.sort_by_key(|e| e.0);
    // A meeting of every day is found once.
    let mut seen = std::collections::HashSet::new();
    all.retain(|e| seen.insert((e.1.is_some(), e.2)));
    all.truncate(MOST);
    let show = |(start, all_day, title, score): (i64, Option<bool>, &str, i32)| {
        // What began before today goes on today.
        let day = Date::of(start).max(today);
        let (glyph, kind, act) = if all_day.is_some() { (g::CALENDAR, tr("Calendar"), Act::ShowDay(day)) } else { (g::TODO, tr("To do"), Act::ShowTab(Tab::Todo)) };
        let time = (all_day == Some(false) && Date::of(start) == day).then(|| minutes(start));
        hit(title, &st.when(day, time), IconRef::Glyph(glyph), kind, act, score - 60)
    };
    all.into_iter().map(show).collect()
}

/// Everything that can be answered at once. Files arrive later, from `file_hit`.
pub fn results(st: &State, query: &str) -> Vec<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let mut v = vec![];
    let comma = smooth_platform::util::decimal_comma();
    // `2027-02-01 - 2026-12-24` would also be a calculation.
    let days = quickadd::sum(q, st.today());
    if let Some(sum) = days {
        let (title, sub, copy) = match sum {
            quickadd::Sum::Day(d) => (smooth_core::i18n::capital(&st.long_date(d)), d.key(), d.key()),
            quickadd::Sum::Days(n) => (smooth_core::i18n::plural(n, "day", "days"), q.to_string(), n.to_string()),
        };
        v.push(hit(&title, &sub, IconRef::Glyph(g::CALENDAR), tr("Result"), Act::Copy(copy), 1000));
    } else if let Some(x) = calc::eval(q, comma, smooth_platform::util::thousand_points()) {
        let s = calc::show(x, comma);
        v.push(hit(&s, q, IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(s.replace(' ', "")), 1000));
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let (sum, timer, url) = (!v.is_empty(), quickadd::timer(q), search::as_url(q));
    if !sum && timer.is_none() && url.is_none() {
        v.extend(quickadd::noted(q, st.now).map(|e| jot(st, q, e)));
    }
    if let Some(s) = timer {
        v.push(hit(&format!("{} {}", tr("Timer"), smooth_core::i18n::exact(s)), "", IconRef::Glyph(g::TIMER), tr("Command"), Act::Timer(s), 990));
    }
    if let Some((name, url)) = search::shortcut(q) {
        v.push(hit(&pair(name, words[1..].join(" ")), "", IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(url), 950));
    }
    let other = search::other_layout(q);
    // Typed in the other layout by mistake. What was typed right comes first.
    let mistaken = |name: &str| other.as_deref().filter(|o| o.is_ascii() || !name.is_ascii()).and_then(|o| search::score_exact(o, name)).map(|s| s - 90);
    let score = |name: &str| search::score(q, name).max(mistaken(name));
    let habits = st.habits.lifts(q);
    let habit = |what: &str| habits.get(what).copied().unwrap_or(0);
    for a in &st.apps {
        if let Some(s) = score(&a.name).max(search::program_score(q, &a.target)) {
            // Something already open or pinned is more likely to be meant.
            let known = st.tasks.iter().any(|t| t.id == a.id) as i32 * 25;
            v.push(app_hit(st, a, s + known + habit(&a.id)));
        }
    }
    let commands: [(&'static str, char, Act); 20] = [
        ("Settings", g::SETTINGS, Act::Open(What::Settings(Page::General))),
        ("Lock", g::LOCK, Act::Session(Session::Lock)),
        ("Sleep", g::MOON, Act::Session(Session::Sleep)),
        ("Hibernate", g::HIBERNATE, Act::Session(Session::Hibernate)),
        ("Restart", g::RESTART, Act::Session(Session::Restart)),
        ("Shut down", g::POWER, Act::Session(Session::ShutDown)),
        ("Sign out", g::SIGN_OUT, Act::Session(Session::SignOut)),
        ("Focus", g::FOCUS, Act::Focus),
        ("Stopwatch", g::TIMER, Act::Stopwatch),
        ("Quick settings", g::SETTINGS, Act::Open(What::Quick(Quick::Main))),
        ("Screenshot", g::PICTURE, Act::Url("ms-screenclip:".into())),
        ("Clipboard", g::STASH, Act::Open(What::Clips)),
        ("Colour picker", g::PICKER, Act::ColorPicker),
        ("Task Manager", g::SPEED, Act::Url(smooth_platform::util::system("taskmgr.exe"))),
        ("Run", g::WINDOW, Act::RunDialog),
        ("Show desktop", g::HIDE, Act::ShowDesktop),
        ("Calendar", g::CALENDAR, Act::Open(What::Calendar)),
        ("Weather", g::SUN, Act::Open(What::Weather)),
        ("Workspaces", g::TASK_VIEW, Act::Open(What::Workspaces)),
        ("Chat", g::CHAT, Act::Open(crate::chat::PANEL)),
    ];
    for (name, glyph, act) in commands {
        if name == "Weather" && st.weather.is_none() || name == "Hibernate" && !st.can_hibernate || name == "Chat" && !st.assistant.ready {
            continue;
        }
        // Nobody wants the computer to restart because of a slip in "reset".
        let found = |name: &str| if matches!(act, Act::Session(_)) { search::score_exact(q, name) } else { score(name) };
        if let Some(s) = found(tr(name)).max(found(name)) {
            v.push(hit(tr(name), smooth_core::APP, IconRef::Glyph(glyph), tr("Command"), act, s - 30));
        }
    }
    for m in &st.cfg.modes.list {
        // By its name, or to see all of them.
        if let Some(s) = score(&m.name).max(score(tr("Mode"))) {
            let on = st.cfg.mode() == Some(m);
            v.push(hit(&pair(tr("Mode"), &m.name), if on { tr("On") } else { smooth_core::APP }, IconRef::Glyph(g::LAYERS), tr("Command"), Act::UseMode((!on).then(|| m.name.clone())), s - 30));
        }
    }
    for w in st.workspaces.iter() {
        if let Some(s) = smooth_core::workspaces::found(q, &w.name) {
            let (sub, act) = if let Some(l) = st.live(w.id).filter(|l| l.alive()) {
                (crate::views::runs::summary(l), Act::Open(What::Run(w.id)))
            } else if w.steps.is_empty() {
                (tr("Put the windows back").into(), Act::PutBack(w.name.clone()))
            } else {
                (tr("Start").into(), Act::RunWorkspace(w.id, false))
            };
            v.push(hit(&w.name, &sub, IconRef::Glyph(g::TASK_VIEW), tr("Command"), act, s - 30));
        }
    }
    // "Windows recovery" is the page "Recovery", while "Windows Update" has it in its name.
    let bare = q.get(..8).filter(|w| w.eq_ignore_ascii_case("windows ")).map(|w| q[w.len()..].trim_start());
    for (name, also, url, glyph) in PAGES {
        let tool = !url.contains(':');
        let found = |q: &str| {
            // Exactly, and more than letters here and there: there are many of them.
            let enough = 230 * q.split_whitespace().count() as i32;
            let called = [*also, tr(also)].into_iter().flat_map(|w| w.split(", ")).filter_map(|w| search::score_exact(q, w)).max().filter(|s| *s > enough);
            let file = tool.then(|| search::program_score(q, url)).flatten();
            search::score(q, tr(name)).max(search::score(q, name)).max(called.map(|s| s - 25)).max(file)
        };
        let Some(s) = found(q).max(bare.and_then(found)).max(mistaken(tr(name))).max(mistaken(name)) else { continue };
        // Windows has some of its tools among its apps.
        if tool && st.apps.iter().any(|a| a.target.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case(url))) {
            continue;
        }
        let (sub, kind, to) = if tool { (*url, tr("App"), smooth_platform::util::system(url)) } else { (tr("Windows settings"), tr("Settings"), url.to_string()) };
        v.push(hit(tr(name), sub, IconRef::Glyph(*glyph), kind, Act::Url(to), s - 45 + habit(url)));
    }
    for w in &st.wins {
        if q.chars().count() >= 3 {
            if let Some(s) = search::score_exact(q, &w.title).max(mistaken(&w.title)).filter(|s| *s > 100) {
                let id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
                v.push(hit(&w.title, &st.app_name(&id), IconRef::App(id), tr("Open window"), Act::Window(w.hwnd), s - 70));
            }
        }
    }
    if st.cfg.search.bookmarks {
        let mut found = bookmarks::find(&st.bookmarks, q);
        if let Some(other) = other.as_deref().filter(|_| found.is_empty()) {
            found = bookmarks::find(&st.bookmarks, other);
        }
        v.extend(found.into_iter().map(|(score, b)| {
            let mut h = hit(&b.name, b.site(), IconRef::Glyph(g::GLOBE), tr("Bookmark"), Act::Url(b.url.clone()), score);
            h.more = vec![(g::COPY, tr("Copy the address"), Act::Copy(b.url.clone()))];
            h
        }));
    }
    if let Some(u) = url {
        v.push(hit(q, tr("Open in the browser"), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(u), 940));
    }
    v.extend(planned(st, q));
    let (name, url) = st.cfg.search.web(q);
    v.push(hit(q, &tr("Search with {}").replace("{}", name), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(url), 40));
    sort(&mut v);
    v
}
/// The name a result is remembered by when it is chosen: apps, tools and pages of the settings. What is typed to find
/// anything else, the web above all, is nobody's business and is not written down.
pub fn habit(h: &Hit) -> Option<&str> {
    match &h.act {
        Act::Launch(id) => Some(id),
        Act::Url(u) => PAGES.iter().map(|p| p.2).find(|p| u == p || !p.contains(':') && u.ends_with(p)),
        _ => None,
    }
}
pub fn sort(v: &mut [Hit]) {
    v.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.len().cmp(&b.title.len())));
}
/// Recompute search results after the app list changed, keeping file hits that arrived earlier.
pub fn refresh(st: &State, query: &str, previous: &[Hit]) -> Vec<Hit> {
    let mut v = results(st, query);
    if !v.is_empty() {
        v.extend(previous.iter().filter(|h| matches!(h.icon, IconRef::File(_))).cloned());
        sort(&mut v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.apps = ["Notepad", "Notion", "Steam", "Calculator"].iter().map(|n| smooth_platform::apps::App { id: n.to_lowercase(), name: n.to_string(), ..Default::default() }).collect();
        st
    }
    #[test]
    fn the_obvious_answer_comes_first() {
        let st = state();
        let first = |q: &str| results(&st, q)[0].title.clone();
        assert_eq!(first("notep"), "Notepad");
        assert_eq!(first("2+2*3"), "8");
        assert_eq!(first("100-10-20+5"), "75");
        assert_eq!(first("timer 10"), "Timer 10m");
        assert_eq!(first("таймер 10"), "Timer 10m");
        assert_eq!(first("таймер 1ч 30м"), "Timer 1h 30m");
        assert_eq!(first("yt lofi beats"), "YouTube: lofi beats");
        assert_eq!(first("rust-lang.org"), "rust-lang.org");
        assert_eq!(first("shut"), "Shut down");
        assert_eq!(first("how tall is the eiffel tower"), "how tall is the eiffel tower");
        assert!(results(&st, "  ").is_empty());
    }
    fn planning() -> State {
        let mut st = state();
        st.now = Date::new(2027, 1, 2).at(12 * 60);
        st
    }
    fn first(st: &State, q: &str) -> Hit {
        results(st, q).remove(0)
    }
    #[test]
    fn an_appointment_can_be_typed_in_start() {
        let st = planning();
        let h = first(&st, "Dentist tomorrow 3pm");
        assert_eq!((h.title.as_str(), h.sub.as_str(), h.kind), ("Dentist", "Sunday, January 3 · 15:00", "Add to the calendar"));
        assert!(matches!(&h.act, Act::Jot(t, true) if t == "Dentist tomorrow 3pm") && habit(&h).is_none());
        assert_eq!(first(&st, "Dentist 9:00").sub, "Today · 9:00", "also when that is over");
        assert!(first(&st, "Dentist March 5 2028 3pm").sub.contains("2028"));
        let h = first(&st, "Gym every monday 6pm");
        assert_eq!((h.sub.as_str(), h.kind), ("Every week · Monday, January 4 · 18:00", "Add to the calendar"));
        let h = first(&st, "Bins every tuesday");
        assert!(h.kind == "Add to the calendar" && h.more.is_empty(), "a thing to do does not come back");
        // Nothing but the web looks like it.
        let h = first(&st, "Groceries tomorrow");
        assert!(h.kind == "Add a to-do" && matches!(&h.more[..], [(_, _, Act::Jot(_, false))]));
    }
    #[test]
    fn noting_down_is_in_nobodys_way() {
        let mut st = planning();
        for name in ["Sunday", "Friday the 13th", "Left 4 Dead 2", "7-Zip", "Forza Horizon 5", "Le Mans 24h", "Office 365"] {
            st.apps.push(App { id: name.into(), name: name.into(), ..Default::default() });
        }
        for name in ["sunday", "friday the 13th", "left 4 dead 2", "7-zip", "forza horizon 5", "le mans 24h", "office 365"] {
            assert!(matches!(&first(&st, name).act, Act::Launch(id) if id.to_lowercase() == name), "{name}");
        }
        for q in ["timer 10", "2+2*3", "today + 90", "24.12. - today", "rust-lang.org", "monday.com", "how tall is the eiffel tower", "photoshop"] {
            assert!(!results(&st, q).iter().any(|h| matches!(h.act, Act::Jot(..))), "{q}");
        }
    }
    #[test]
    fn what_is_planned_is_found() {
        let mut st = planning();
        let today = st.today();
        let event = |title: &str, start: i64, end: i64| smooth_core::ics::Event { title: title.into(), place: String::new(), start, end, all_day: false, link: None };
        st.events = vec![event("Standup", today.add(-1).at(600), today.add(-1).at(615)), event("Conference", today.add(-1).at(600), today.add(1).at(600))];
        st.events.extend((1..50).map(|d| event("Standup", today.add(d).at(600), today.add(d).at(615))));
        st.own =
            [(-1, "Dentist before"), (1, "Dentist")].map(|(d, t)| smooth_core::store::OwnEvent { title: t.into(), start: today.add(d).at(900), all_day: Some(false), ..Default::default() }).into();
        st.todos = [("Water the flowers", false), ("Water the trees", true)].map(|(t, done)| smooth_core::store::Todo { text: t.into(), done, day: today.add(-3) }).into();
        let found = |st: &State, q: &str| results(st, q).into_iter().filter(|h| matches!(h.act, Act::ShowDay(_) | Act::ShowTab(_))).map(|h| (h.title, h.sub)).collect::<Vec<_>>();
        let one = |title: &str, sub: &str| vec![(title.to_string(), sub.to_string())];
        assert_eq!(found(&st, "stand"), one("Standup", "Sunday, January 3 · 10:00"));
        assert_eq!(found(&st, "dentist"), one("Dentist", "Sunday, January 3 · 15:00"));
        assert_eq!(found(&st, "conference"), one("Conference", "Today"), "it goes on");
        assert_eq!(found(&st, "water"), one("Water the flowers", "Today"));
        assert!(found(&st, "wa").is_empty());
        let h = first(&st, "dentist");
        assert!(matches!(h.act, Act::ShowDay(d) if d == today.add(1)) && habit(&h).is_none());
        // It stays where it is when the files come.
        let file = file_hit(&smooth_platform::files::Hit { name: "dentist.pdf".into(), path: r"C:\dentist.pdf".into(), folder: false });
        assert_eq!(refresh(&st, "dentist", &[file])[0].title, "Dentist");
        st.cfg.home.todo = false;
        assert!(found(&st, "water").is_empty(), "there would be nowhere to show it");
    }
    #[test]
    fn bookmarks_are_found_if_they_are_wanted() {
        let mut st = state();
        st.apps.extend(["GitHub Desktop", "Chrome"].map(|n| App { id: n.into(), name: n.into(), ..Default::default() }));
        let page = |name: &str, url: &str| format!(r#"{{"name":"{name}","url":"{url}"}}"#);
        let inside = [
            page("GitHub", "https://github.com/?token=1"),
            page("Shut down", "https://a.org"),
            page("Display", "https://b.org"),
            page("Impôts – Accueil", "https://www.impots.gouv.fr/"),
            page("Chrome", "https://c.org"),
        ];
        let many = (0..8).map(|i| page("Recipe", &format!("https://cake.com/{i}"))).collect::<Vec<_>>().join(",");
        st.bookmarks = bookmarks::read(&format!(r#"{{"roots":{{"other":{{"children":[{},{{"name":"Food","children":[{many}]}}]}}}}}}"#, inside.join(","))).unwrap();
        let found = |st: &State, q: &str| results(st, q).into_iter().filter(|h| h.kind == "Bookmark").map(|h| h.title).collect::<Vec<_>>();
        assert!(found(&st, "github").is_empty() && found(&st, "recipe").is_empty(), "nobody asked for them");
        st.cfg.search.bookmarks = true;
        assert_eq!(found(&st, "impots"), ["Impôts – Accueil"]);
        assert_eq!(found(&st, "food recipe").len(), 5);
        let all = results(&st, "github");
        assert_eq!((all[0].title.as_str(), all[1].title.as_str(), all[1].sub.as_str()), ("GitHub Desktop", "GitHub", "github.com"));
        assert!(habit(&all[1]).is_none(), "they are not written down");
        assert!(matches!(results(&st, "shut")[0].act, Act::Session(Session::ShutDown)));
        for (q, kind) in [("chrome", "App"), ("shut down", "Command"), ("display", "Settings")] {
            assert_eq!(results(&st, q)[0].kind, kind, "{q}");
        }
    }
    #[test]
    fn workspaces_are_found_by_their_names() {
        let mut st = state();
        st.workspaces = serde_json::from_str(r#"[{"name":"Writing","windows":[{"app":"notepad","screen":"a","at":[0,0,0.5,1]}]}]"#).unwrap();
        assert!(matches!(&first(&st, "writing").act, Act::PutBack(n) if n == "Writing"));
        assert!(matches!(first(&st, "workspaces").act, Act::Open(What::Workspaces)));
        st.workspaces = serde_json::from_str(r#"[{"id":3,"name":"Shop","steps":[{"do":"pause","secs":1}]}]"#).unwrap();
        for typed in ["shop", "start shop", "lance-moi le workspace shop"] {
            assert!(matches!(first(&st, typed).act, Act::RunWorkspace(3, false)), "{typed}");
        }
        assert!(results(&st, "do not start shop").iter().all(|h| !matches!(h.act, Act::RunWorkspace(..))));
        st.runs = vec![smooth_core::runs::Live::begin(st.workspaces.by_id(3).unwrap().clone()).0];
        assert!(matches!(first(&st, "shop").act, Act::Open(What::Run(3))), "it runs already");
    }
    #[test]
    fn modes_are_found_by_their_names() {
        let mut st = state();
        st.cfg.modes.list = ["Work", "Evening"].map(|n| smooth_core::config::Mode { name: n.into(), ..Default::default() }).into();
        assert!(matches!(&first(&st, "evening").act, Act::UseMode(Some(n)) if n == "Evening"));
        st.cfg.use_mode(Some("Evening"));
        let h = first(&st, "evening");
        assert!(matches!(h.act, Act::UseMode(None)) && h.sub == "On", "the same again leaves it");
        assert_eq!(results(&st, "mode").iter().filter(|h| matches!(h.act, Act::UseMode(_))).count(), 2);
    }
    #[test]
    fn an_app_hidden_from_the_bar_can_be_pinned_there_again() {
        let mut st = state();
        st.cfg.bar.pins = Some(vec!["notion".into()]);
        let bar = |st: &State| with_app(st, "notion")[1].last().map(|a| a.1);
        assert_eq!(bar(&st), Some("Unpin from the bar"));
        st.cfg.bar.hidden_apps.push("notion".into());
        assert_eq!(bar(&st), Some("Pin to the bar"));
        assert_eq!(with_app(&st, "notion")[1][0].1, "Unpin from Start", "there it still is");
    }
    #[test]
    fn a_slip_finds_an_app_but_ends_no_session() {
        let st = state();
        assert_eq!(results(&st, "claculator")[0].title, "Calculator");
        for q in ["reset", "shot down", "sleap"] {
            assert!(!results(&st, q).iter().any(|h| matches!(h.act, Act::Session(_))), "{q}");
        }
        assert!(matches!(results(&st, "restart")[0].act, Act::Session(Session::Restart)));
    }
    #[test]
    fn the_wrong_layout_finds_the_same() {
        let mut st = state();
        (st.apps[0].name, st.apps[1].name) = ("Discord".into(), "Блокнот".into());
        for (typed, found) in [("вшысщкв", "Discord"), (",kjryjn", "Блокнот"), ("ыщгтв", "Sound")] {
            assert_eq!(results(&st, typed)[0].title, found);
        }
        assert!(!results(&st, "куыефке").iter().any(|h| matches!(h.act, Act::Session(_))), "that is restart");
        st.apps[2].name = "вшысщкв".into();
        assert_eq!(results(&st, "вшысщкв")[0].title, "вшысщкв");
    }
    #[test]
    fn a_hit_uses_the_matched_app_for_its_name_and_actions() {
        let st = state();
        let app = App { id: "notes".into(), name: "Notes".into(), target: r"C:\Notes\notes.exe".into(), remove: Remove::Entry(Default::default()), ..Default::default() };
        let h = app_hit(&st, &app, 100);
        assert_eq!(h.title, app.name);
        assert!(h.more.iter().any(|m| matches!(&m.2, Act::Reveal(path) if path == &app.target)));
        assert!(h.more.iter().any(|m| matches!(&m.2, Act::Open(What::Menu(Menu::Uninstall(id))) if id == &app.id)));
    }
    #[test]
    fn what_was_chosen_before_comes_first() {
        let mut st = state();
        let first = |st: &State, q: &str| results(st, q)[0].title.clone();
        assert_eq!(first(&st, "not"), "Notion");
        let chosen = results(&st, "not").into_iter().find(|h| h.title == "Notepad").unwrap();
        st.habits.learn("not", habit(&chosen).unwrap(), 1);
        assert_eq!((first(&st, "not"), first(&st, "no"), first(&st, "noti")), ("Notepad".into(), "Notepad".into(), "Notion".into()));
        assert!(results(&st, "zzzz").iter().all(|h| habit(h).is_none()), "the web is not remembered");
    }
    #[test]
    fn settings_answer_to_what_people_call_them() {
        let st = state();
        for (q, name) in [
            ("dark mode", "Colours"),
            ("resolution", "Display"),
            ("add or remove", "Installed apps"),
            ("bitlocker", "Device encryption"),
            ("environment var", "Advanced system settings"),
            ("restore point", "Create a restore point"),
            ("time zone", "Date and time"),
        ] {
            let found: Vec<_> = results(&st, q).into_iter().filter(|h| h.title == name).collect();
            assert!(found.len() == 1 && results(&st, q)[0].title == name, "{q}");
        }
        assert!(!results(&st, "rkm").iter().any(|h| h.title == "Colours"), "letters here and there are not enough");
    }
    #[test]
    fn a_page_is_found_with_windows_in_front() {
        let st = state();
        let first = |q: &str| results(&st, q)[0].title.clone();
        for (typed, page) in [
            ("windows recovery", "Recovery"),
            ("Windows restore point", "Create a restore point"),
            ("windows bluetooth", "Bluetooth and devices"),
            ("windows sound", "Sound"),
            ("windows update", "Windows Update"),
        ] {
            assert_eq!(first(typed), page, "{typed}");
        }
        assert!(!results(&st, "windows notepad").iter().any(|h| h.title == "Notepad"), "only what belongs to Windows");
    }
    #[test]
    fn a_program_is_found_by_its_file() {
        let mut st = state();
        for (id, name, target) in [("git", "Git CMD", r"C:\Git\git-cmd.exe"), ("cmd", "Eingabeaufforderung", r"C:\Windows\System32\cmd.exe"), ("chat", "Chat", r"C:\Chat\Update.exe")] {
            st.apps.push(App { id: id.into(), name: name.into(), target: target.into(), ..Default::default() });
        }
        for (q, name) in [("cmd", "Eingabeaufforderung"), ("CMD.exe", "Eingabeaufforderung"), ("git cmd", "Git CMD"), ("devmgmt.msc", "Device Manager"), ("diskmgmt", "Disk Management")] {
            assert_eq!(results(&st, q)[0].title, name, "{q}");
        }
        assert!(!results(&st, "update").iter().any(|h| h.title == "Chat"));
    }
    #[test]
    fn tools_of_windows_are_found_once() {
        let mut st = state();
        let hits = |st: &State| results(st, "device man").into_iter().filter(|h| h.title.starts_with("Device")).collect::<Vec<_>>();
        let found = hits(&st);
        assert!(matches!(&found[..], [Hit { act: Act::Url(u), .. }] if u.to_lowercase().ends_with(r"\system32\devmgmt.msc")), "by its full path");
        assert_eq!(habit(&found[0]), Some("devmgmt.msc"));
        // Some have it in their Start menu.
        (st.apps[0].name, st.apps[0].target) = ("Device Manager".into(), r"C:\Windows\system32\devmgmt.msc".into());
        assert!(matches!(&hits(&st)[..], [Hit { act: Act::Launch(_), .. }]));
    }
    #[test]
    fn what_win_x_offers_is_found_by_its_name() {
        let st = state();
        for name in [
            "Installed apps",
            "Power options",
            "Event Viewer",
            "About this PC",
            "Device Manager",
            "Network connections",
            "Disk Management",
            "Computer Management",
            "Services",
            "Task Manager",
            "Run",
            "Show desktop",
        ] {
            assert_eq!(results(&st, name)[0].title, name);
        }
    }
    #[test]
    fn hibernate_is_found_only_while_windows_has_it() {
        let mut st = state();
        let found = |st: &State| results(st, "hiber").iter().any(|h| matches!(h.act, Act::Session(Session::Hibernate)));
        assert!(!found(&st));
        st.can_hibernate = true;
        assert!(found(&st));
    }
    #[test]
    fn pinning_from_the_results_can_be_taken_back() {
        let mut st = state();
        st.results = results(&st, "notep");
        let can = |st: &State, on: bool| st.results[0].more.iter().any(|m| matches!(&m.2, Act::StartPin(id, x) if id == "notepad" && *x == on));
        assert!(can(&st, true) && !can(&st, false));
        st.cfg.bar.start_pins = Some(smooth_core::start::StartPins::from_bar(&["notepad".into()]));
        pins_changed(&mut st);
        assert!(can(&st, false) && !can(&st, true));
        let pins = st.cfg.bar.start_pins.as_mut().unwrap();
        use smooth_core::start::Tile;
        pins.set_pin("notion", true);
        pins.group(&Tile::App("notepad".into()), &Tile::App("notion".into()), "Tools");
        pins_changed(&mut st);
        assert!(can(&st, false) && !can(&st, true));
        st.cfg.bar.start_pins.as_mut().unwrap().set_pin("notepad", false);
        pins_changed(&mut st);
        assert!(can(&st, true) && !can(&st, false));
        assert!(st.results.iter().filter(|h| !matches!(h.act, Act::Launch(_))).all(|h| h.more.is_empty()));
    }
    #[test]
    fn an_app_can_be_found_and_removed() {
        let mut st = state();
        let what = |st: &State, id: &str| with_app(st, id).concat().iter().map(|m| m.1).collect::<Vec<_>>();
        let (at, off) = ("Open file location", "Uninstall…");
        assert!(![at, off].iter().any(|t| what(&st, "notepad").contains(t)));
        (st.apps[0].target, st.apps[0].remove) = (r"C:\Notes\n.exe".into(), Remove::Entry(Default::default()));
        assert!([at, off].iter().all(|t| what(&st, "notepad").contains(t)));
        // Nothing goes without a question.
        assert!(with_app(&st, "notepad")[2].iter().all(|m| matches!(&m.2, Act::Open(What::Menu(Menu::Uninstall(id))) if id == "notepad")));
        (st.apps[1].id, st.apps[1].place) = ("Notion_x!App".into(), r"C:\Apps\Notion".into());
        assert!([at, "App settings"].iter().all(|t| what(&st, "Notion_x!App").contains(t)));
        assert!(what(&st, r"D:\tool.exe").contains(&at));
    }
    /// Reads the sources, so that no text of the interface is forgotten.
    #[test]
    fn everything_has_a_translation() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                if f.path().is_dir() {
                    walk(&f.path(), out);
                } else if f.path().extension().is_some_and(|e| e == "rs") {
                    let s = std::fs::read_to_string(f.path()).unwrap();
                    out.extend(s.split("tr(\"").skip(1).filter_map(|t| Some(t[..t.find("\")")?].to_string())));
                }
            }
        }
        let mut all: Vec<String> = PAGES.iter().flat_map(|p| [p.0, p.1]).filter(|t| !t.is_empty()).map(String::from).collect();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        all.retain(|t| !t.contains("\").skip"));
        assert!(all.len() > 300);
        let missing: Vec<_> = all.iter().filter(|t| !smooth_core::i18n::known(t)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
    #[test]
    fn the_web_is_always_an_option() {
        assert!(results(&state(), "zzzz").iter().any(|h| matches!(&h.act, Act::Url(u) if u.contains("zzzz"))));
    }
    #[test]
    fn refresh_drops_uninstalled_apps_and_keeps_files() {
        let mut st = state();
        let mut prev = results(&st, "notep");
        prev.push(file_hit(&smooth_platform::files::Hit { name: "notes.txt".into(), path: r"C:\notes.txt".into(), folder: false }));
        st.apps.retain(|a| a.id != "notepad");
        let after = refresh(&st, "notep", &prev);
        assert!(!after.iter().any(|h| matches!(&h.act, Act::Launch(id) if id == "notepad")));
        assert!(after.iter().any(|h| matches!(&h.icon, IconRef::File(p) if p == r"C:\notes.txt")));
    }
}
