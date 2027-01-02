//! From programs to what somebody has typed: `npm run dev` is four of them, one below the other. The folder they work in is nothing
//! Windows tells, so it is put together from paths that can be seen, and only taken if what belongs in there is there.
use super::{From, Item, Note, Process, Raw, Sort, Window};
use crate::edits::words;
use crate::steps::{absolute, line, stem, Shell, Step, What};
use serde_json::Value;
use std::collections::HashMap;

/// A window of an editor, as it has written it down itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Opened {
    /// A folder, or the file of a workspace.
    Here(String),
    /// On another computer or in WSL, by its whole address.
    Away(String),
}
impl Opened {
    /// What its title calls it.
    fn name(&self) -> String {
        let (Opened::Here(p) | Opened::Away(p)) = self;
        let last = p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default();
        last.strip_suffix(".code-workspace").unwrap_or(last).to_lowercase()
    }
    pub(super) fn args(&self) -> Vec<String> {
        let all: &[&str] = match self {
            Opened::Here(p) => &["-n", p],
            Opened::Away(u) => &["-n", if u.ends_with(".code-workspace") { "--file-uri" } else { "--folder-uri" }, u],
        };
        all.iter().map(|a| a.to_string()).collect()
    }
    fn folder(&self) -> Option<&str> {
        match self {
            Opened::Here(p) if p.to_lowercase().ends_with(".code-workspace") => p.rsplit_once('\\').map(|p| p.0),
            Opened::Here(p) => Some(p),
            Opened::Away(_) => None,
        }
    }
}
/// The windows in the `storage.json` of VS Code, and of everything that is made of it.
pub fn opened(json: &str) -> Vec<Opened> {
    let Ok(all) = serde_json::from_str::<Value>(json) else { return vec![] };
    let state = &all["windowsState"];
    let list = state["openedWindows"].as_array().into_iter().flatten().chain([&state["lastActiveWindow"]]);
    let mut out = vec![];
    for w in list {
        let Some(uri) = w["folder"].as_str().or_else(|| w["workspaceIdentifier"]["configURIPath"].as_str()) else { continue };
        let away = uri.starts_with("vscode-remote://") && uri.len() < 2000 && !uri.chars().any(|c| c.is_whitespace() || c == '"' || crate::scanned::hidden(c));
        let one = super::from_file(uri).map(Opened::Here).or_else(|| away.then(|| Opened::Away(uri.into())));
        out.extend(one.filter(|o| !out.contains(o)));
    }
    out
}
/// Which of them each window shows, and whether that is certain.
pub(super) fn projects(raw: &Raw) -> Vec<Option<(Opened, bool)>> {
    let mut free: Vec<&(String, Opened)> = raw.editors.iter().collect();
    let of = |w: &Window| (w.sort() == Sort::Editor).then(|| stem(&w.exe));
    let mut out: Vec<Option<(Opened, bool)>> = vec![None; raw.windows.len()];
    for (w, o) in raw.windows.iter().zip(&mut out) {
        let Some(program) = of(w) else { continue };
        // The file in front is in the title too, and can be called like a folder. The folder comes behind it.
        let parts: Vec<String> = w.title.replace(" — ", " - ").split(" - ").map(|p| p.trim().trim_start_matches('●').trim().to_lowercase()).collect();
        let is = |name: &str| parts.iter().rposition(|p| p == name || p.strip_prefix(name).is_some_and(|r| r.starts_with(" [") || r.starts_with(" (")));
        let best = free.iter().enumerate().filter(|f| f.1 .0 == program).filter_map(|(n, f)| Some((is(&f.1.name())?, n))).max_by_key(|b| b.0);
        *o = best.map(|(_, n)| (free.remove(n).1.clone(), true));
    }
    // One window and one folder are left: they belong together, unless the window has none.
    for program in super::EDITORS {
        let left: Vec<usize> = (0..out.len()).filter(|n| out[*n].is_none() && of(&raw.windows[*n]).as_deref() == Some(program)).collect();
        let rest: Vec<&&(String, Opened)> = free.iter().filter(|f| f.0 == program).collect();
        if let ([n], [one]) = (&left[..], &rest[..]) {
            out[*n] = Some((one.1.clone(), false));
        }
    }
    out
}

/// A whole path in a title, if there is such a thing.
pub(super) fn path_in(title: &str, there: &dyn Fn(&str) -> bool) -> Option<String> {
    // Git Bash writes `MINGW64:/c/shop`.
    let unix = title.split_once(":/").map(|(_, r)| r).filter(|r| title.starts_with("M") && r.as_bytes().get(1).is_none_or(|c| *c == b'/'));
    let at = |t: &str| t.char_indices().map(|(i, _)| i).find(|i| absolute(&t[*i..]) && !t[*i..].starts_with('\\'));
    let whole = match unix {
        Some(r) => format!("{}:\\{}", r.chars().next().filter(char::is_ascii_alphabetic)?.to_ascii_uppercase(), r.get(2..).unwrap_or_default().replace('/', "\\")),
        None => title[at(title)?..].to_string(),
    };
    // What the program adds stands behind it.
    let mut ends: Vec<usize> = [" - ", " — ", " (", " •", "*"].iter().flat_map(|s| whole.match_indices(s).map(|m| m.0)).collect();
    ends.push(whole.len());
    ends.sort_by_key(|e| std::cmp::Reverse(*e));
    ends.into_iter().map(|e| whole[..e].trim_end()).find(|p| there(p)).map(String::from)
}

/// Whether somebody can type into it, and it is not only there for one command.
fn waits(p: &Process) -> bool {
    let args = words(&p.line);
    let low: Vec<String> = args.iter().skip(1).map(|a| a.to_lowercase()).collect();
    match stem(&p.exe).as_str() {
        "cmd" => !low.iter().any(|a| a.starts_with("/c")),
        "powershell" | "pwsh" => {
            if low.iter().any(|a| a.starts_with("-noe")) {
                return true;
            }
            let mut all = low.iter();
            while let Some(a) = all.next() {
                let option = a.trim_start_matches(['-', '/']);
                match option {
                    _ if !a.starts_with(['-', '/']) => return false,
                    o if o.starts_with("ex") || o == "ep" || o.starts_with('w') || o.starts_with("conf") || o.starts_with("version") || o.ends_with("format") => drop(all.next()),
                    o if o.starts_with(['c', 'f', 'e']) => return false,
                    _ => {}
                }
            }
            true
        }
        "bash" | "zsh" | "sh" | "fish" | "nu" => {
            let mut all = low.iter();
            while let Some(a) = all.next() {
                match a.as_str() {
                    "--init-file" | "--rcfile" => drop(all.next()),
                    "-c" => return false,
                    a if !a.starts_with('-') => return false,
                    _ => {}
                }
            }
            true
        }
        "wsl" => !low.iter().any(|a| matches!(a.as_str(), "-e" | "--exec" | "--" | "-c")),
        _ => false,
    }
}

struct Tree<'a> {
    below: HashMap<u32, Vec<&'a Process>>,
}
impl<'a> Tree<'a> {
    fn of(all: &'a [Process]) -> Tree<'a> {
        let by: HashMap<u32, &Process> = all.iter().map(|p| (p.pid, p)).collect();
        let mut below: HashMap<u32, Vec<&Process>> = HashMap::new();
        // Numbers are used again: nobody is older than who started them.
        for p in all.iter().filter(|p| p.pid != p.parent && by.get(&p.parent).is_none_or(|q| q.since == 0 || p.since == 0 || p.since >= q.since)) {
            below.entry(p.parent).or_default().push(p);
        }
        below.values_mut().for_each(|v| v.sort_by_key(|p| (p.since, p.pid)));
        Tree { below }
    }
    fn children(&self, pid: u32) -> Vec<&'a Process> {
        let host = |p: &&&Process| !matches!(stem(&p.exe).as_str(), "conhost" | "openconsole");
        self.below.get(&pid).into_iter().flatten().filter(host).copied().collect()
    }
    /// It and everything that came from it.
    fn whole(&self, p: &'a Process) -> Vec<&'a Process> {
        let (mut out, mut n) = (vec![p], 0);
        while n < out.len() && out.len() < 200 {
            for c in self.children(out[n].pid) {
                if !out.iter().any(|o| o.pid == c.pid) {
                    out.push(c);
                }
            }
            n += 1;
        }
        out
    }
    /// What was typed below it, and the shells where nothing runs. `strict`: only below a shell, as an editor starts many things itself.
    fn walk(&self, p: &'a Process, inside: bool, strict: bool, deep: usize, out: &mut (Vec<&'a Process>, Vec<&'a Process>)) {
        if deep > 12 {
            return;
        }
        let before = out.0.len();
        for c in self.children(p.pid) {
            if waits(c) {
                self.walk(c, true, strict, deep + 1, out);
            } else if inside || !strict {
                out.0.push(c);
            } else if stem(&c.exe) == stem(&p.exe) {
                self.walk(c, false, strict, deep + 1, out);
            }
        }
        if inside && out.0.len() == before {
            out.1.push(p);
        }
    }
}

/// What is found by its name wherever somebody is, so that the place it is in need not be written down.
const TOOLS: [&str; 46] = [
    "node",
    "bun",
    "deno",
    "python",
    "python3",
    "py",
    "pip",
    "uv",
    "poetry",
    "cargo",
    "rustup",
    "dotnet",
    "go",
    "java",
    "mvn",
    "gradle",
    "php",
    "composer",
    "ruby",
    "bundle",
    "rails",
    "docker",
    "docker-compose",
    "podman",
    "kubectl",
    "helm",
    "flask",
    "uvicorn",
    "gunicorn",
    "django-admin",
    "hugo",
    "make",
    "cmake",
    "git",
    "gh",
    "ssh",
    "stripe",
    "ngrok",
    "caddy",
    "adb",
    "flutter",
    "dart",
    "mongod",
    "redis-server",
    "vim",
    "nvim",
];
/// Scripts of Node that are commands of their own.
const SCRIPTS: [(&str, &str); 7] = [("npm-cli.js", "npm"), ("npx-cli.js", "npx"), ("pnpm.cjs", "pnpm"), ("pnpm.js", "pnpm"), ("yarn.js", "yarn"), ("yarn.cjs", "yarn"), ("pnpx.cjs", "pnpx")];
/// Folders a project has its own programs in.
const OWN: [&str; 7] = [r"\.venv\", r"\venv\", r"\env\", r"\node_modules\", r"\target\debug\", r"\target\release\", r"\bin\debug\"];
/// Words that say that something goes on.
const SERVES: [&str; 11] = ["dev", "develop", "serve", "server", "runserver", "start", "start:dev", "watch", "preview", "http.server", "up"];
const SERVERS: [&str; 12] = ["vite", "uvicorn", "gunicorn", "hypercorn", "hugo", "nginx", "caddy", "redis-server", "mongod", "mysqld", "postgres", "json-server"];

/// The command as somebody would write it, what it is called, and what it is given.
struct Typed {
    line: String,
    shell: Shell,
    name: String,
    args: Vec<String>,
}
fn own(path: &str) -> bool {
    let p = path.to_lowercase().replace('/', "\\");
    OWN.iter().any(|o| p.contains(o)) && !p.contains(r"\nodejs\") && !p.contains(r"\appdata\")
}
fn typed(p: &Process) -> Typed {
    let all = words(&p.line);
    let program = stem(if p.exe.is_empty() { all.first().map_or("", String::as_str) } else { &p.exe });
    let given = all.get(1..).unwrap_or_default().to_vec();
    if program == "cmd" {
        // What stands behind `/c`, without the quotes around all of it.
        let low = p.line.to_lowercase();
        if let Some(at) = low.find("/c ").filter(|_| low.len() == p.line.len()) {
            let inner = p.line[at + 3..].trim();
            let inner = inner.strip_prefix('"').and_then(|i| i.strip_suffix('"')).filter(|i| !i.is_empty()).unwrap_or(inner);
            let first = words(inner).first().map_or(String::new(), |w| stem(w));
            return Typed { line: inner.into(), shell: Shell::Cmd, name: first, args: words(inner).into_iter().skip(1).collect() };
        }
    }
    let script = |w: &String| {
        let file = w.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
        (program == "node").then(|| SCRIPTS.iter().find(|s| s.0 == file).map(|s| s.1)).flatten()
    };
    let (name, args, known, shell) = match given.first().and_then(script) {
        // Those are files of `cmd` itself, and only there they get exactly what is written.
        Some(s) => (s.to_string(), given[1..].to_vec(), true, Shell::Cmd),
        None => {
            let known = TOOLS.contains(&program.as_str()) && !own(&p.exe);
            (program, given, known, Shell::PowerShell)
        }
    };
    // No sign that a shell would take for its own.
    let plain = |a: &String| !a.is_empty() && !a.starts_with(['@', '~']) && a.chars().all(|c| c.is_alphanumeric() || " -_./:\\=+@".contains(c));
    if known && args.iter().all(plain) {
        let text = [name.clone(), line(&args)].join(" ").trim_end().to_string();
        return Typed { line: text, shell, name, args };
    }
    // To the letter as it runs now, and with the whole path of the program.
    let exact = match all.first() {
        Some(first) if !absolute(first) && absolute(&p.exe) => [crate::steps::quoted(&p.exe), line(&all[1..])].join(" ").trim_end().to_string(),
        Some(_) => p.line.trim().into(),
        None => crate::steps::quoted(&p.exe),
    };
    Typed { line: exact, shell: Shell::None, name, args }
}

/// The files of which one has to be in the folder of such a command.
fn needs(t: &Typed) -> Vec<String> {
    let first = t.args.iter().find(|a| !a.starts_with('-'));
    let of = |all: &[&str]| all.iter().map(|f| f.to_string()).collect();
    match t.name.as_str() {
        "npm" | "pnpm" | "yarn" => of(&["package.json"]),
        "cargo" => of(&["Cargo.toml"]),
        "go" => of(&["go.mod"]),
        "make" => of(&["Makefile", "makefile"]),
        "docker" | "docker-compose" | "podman" if t.args.iter().any(|a| a == "up") => of(&["docker-compose.yml", "docker-compose.yaml", "compose.yaml", "compose.yml"]),
        "python" | "python3" | "py" | "node" | "php" | "ruby" | "deno" | "bun" => {
            // `python -m http.server` is about no file.
            first.filter(|f| !absolute(f) && !t.args.iter().any(|a| a == "-m" || a == "-c" || a == "-e") && (f.contains('.') || *f == "artisan")).map(|f| f.replace('/', "\\")).into_iter().collect()
        }
        _ => vec![],
    }
}
/// The folder in front of one of those a project has.
fn before(path: &str) -> Option<String> {
    let path = path.replace('/', "\\");
    let low = path.to_lowercase();
    (absolute(&path) && low.len() == path.len() && own(&path)).then(|| OWN.iter().filter_map(|o| low.find(o)).min()).flatten().map(|n| path[..n].to_string()).filter(|p| p.len() > 2)
}

/// Where a command works, and whether that is certain.
fn folder(t: &Typed, whole: &[&Process], titles: &[&str], projects: &[String], there: &dyn Fn(&str) -> bool) -> Option<(String, bool)> {
    let needs = needs(t);
    let fits = |f: &str| if needs.is_empty() { there(f) } else { needs.iter().any(|n| there(&format!("{}\\{n}", f.trim_end_matches('\\')))) };
    for (n, a) in t.args.iter().enumerate() {
        let value =
            a.strip_prefix("--cwd=").or_else(|| a.strip_prefix("--prefix=")).or_else(|| matches!(a.as_str(), "--cwd" | "--prefix" | "-C").then(|| t.args.get(n + 1)).flatten().map(String::as_str));
        if let Some(v) = value.filter(|v| absolute(v) && there(v)) {
            return Some((v.into(), true));
        }
    }
    let seen = whole.iter().flat_map(|p| words(&p.line).into_iter().chain([p.exe.clone()])).filter_map(|w| before(&w));
    if let Some(f) = seen.into_iter().find(|f| fits(f)) {
        // The file that has to be there says the same.
        return Some((f, !needs.is_empty()));
    }
    if let Some(f) = titles.iter().find_map(|t| path_in(t, there)).filter(|f| fits(f)) {
        return Some((f, true));
    }
    let mut all: Vec<&String> = projects.iter().filter(|p| fits(p)).collect();
    all.dedup();
    if let [one] = all[..] {
        return Some((one.clone(), false));
    }
    let script = t.args.iter().find(|a| !a.starts_with('-')).filter(|a| absolute(a) && there(a) && needs.is_empty());
    script.and_then(|s| s.rsplit_once(['\\', '/'])).map(|s| (s.0.to_string(), false)).filter(|s| s.0.len() > 2)
}

/// The one of its ports that a page is about.
fn port(mut all: Vec<u16>, text: &str, pages: &[u16]) -> Option<u16> {
    // For finding mistakes, and for telling a page that something has changed.
    const OTHERS: [u16; 6] = [9229, 9230, 24678, 35729, 5678, 49152];
    all.sort();
    all.dedup();
    let said: Vec<u16> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let find = |f: &dyn Fn(&u16) -> bool| all.iter().copied().find(|p| f(p));
    find(&|p| said.contains(p)).or_else(|| find(&|p| pages.contains(p))).or_else(|| find(&|p| !OTHERS.contains(p) && *p < 49152))
}

/// The terminals themselves, and the commands that run in them or in an editor.
pub(super) fn find(raw: &Raw, pages: &[u16], there: &dyn Fn(&str) -> bool) -> (Vec<Item>, Vec<Item>) {
    let tree = Tree::of(&raw.processes);
    let folders = |editor: Option<&Window>| -> Vec<String> {
        let of = editor.map(|w| stem(&w.exe));
        raw.editors.iter().filter(|e| of.as_ref().is_none_or(|o| *o == e.0)).filter_map(|e| e.1.folder().map(String::from)).collect()
    };
    let (mut terminals, mut jobs, mut seen) = (vec![], vec![], vec![]);
    for w in &raw.windows {
        let sort = w.sort();
        if !matches!(sort, Sort::Terminal | Sort::Editor) {
            continue;
        }
        let first = !seen.contains(&w.pid);
        seen.push(w.pid);
        let none = Process { pid: w.pid, exe: w.exe.clone(), ..Default::default() };
        let root = raw.processes.iter().find(|p| p.pid == w.pid);
        // Several windows of one program cannot be told apart from here, so what runs there belongs to none of them.
        let alone = raw.windows.iter().filter(|o| o.pid == w.pid).count() == 1;
        let titles: Vec<&str> = if alone && sort == Sort::Terminal { vec![&w.title] } else { vec![] };
        let (mut found, mut idle) = (vec![], vec![]);
        if let Some(root) = root {
            let mut out = (vec![], vec![]);
            if sort == Sort::Terminal && w.console && !waits(root) {
                out.0.push(root);
            } else {
                tree.walk(root, waits(root), sort == Sort::Editor, 0, &mut out);
            }
            (found, idle) = out;
        }
        if sort == Sort::Terminal {
            let at = idle.iter().find_map(|p| given(p)).or_else(|| titles.iter().find_map(|t| path_in(t, there))).filter(|f| there(f));
            let program = if w.console { root.unwrap_or(&none).exe.clone() } else { w.target.clone() };
            let tabs = stem(&w.exe).starts_with("windowsterminal");
            let what = match &at {
                Some(f) if tabs => What::App { target: "wt".into(), args: vec!["-d".into(), f.clone()] },
                _ => What::App { target: program, args: vec![] },
            };
            // A double click on a program has opened this window for it, which it will have again.
            if !(w.console && found.iter().any(|p| p.pid == w.pid)) {
                let mut i = Item::new(w, what, if at.is_some() { From::Title } else { From::Window }, true);
                i.step.folder = at.filter(|_| !tabs);
                i.on = !idle.is_empty() || found.is_empty();
                terminals.push(i);
            }
        }
        if !first {
            continue;
        }
        let projects = folders((sort == Sort::Editor).then_some(w));
        for p in found {
            let (t, whole) = (typed(p), tree.whole(p));
            if t.line.is_empty() {
                continue;
            }
            let ports: Vec<u16> = raw.ports.iter().filter(|l| whole.iter().any(|p| p.pid == l.1)).map(|l| l.0).collect();
            let text: Vec<&str> = whole.iter().map(|p| p.line.as_str()).collect();
            let port = port(ports, &text.join(" "), pages);
            let serves = port.is_some() || SERVERS.contains(&t.name.as_str()) || t.args.iter().any(|a| SERVES.contains(&a.to_lowercase().as_str()) || a.starts_with("dev:"));
            let at = folder(&t, &whole, &titles, &projects, there);
            // Somebody types into what is no server, so it needs a window.
            let what = What::Run { line: t.line, shell: t.shell, shown: !serves, lasts: true };
            let mut i = Item::new(w, what, From::Command, at.as_ref().is_some_and(|a| a.1));
            i.step = Step { name: String::new(), folder: at.map(|a| a.0), ..i.step };
            (i.places, i.app, i.port) = (vec![], String::new(), port);
            i.notes.extend((!serves).then_some(Note::Unclear));
            jobs.push((p.since, i));
        }
    }
    jobs.sort_by_key(|j| j.0);
    (terminals, jobs.into_iter().map(|j| j.1).collect())
}
/// The folder a shell was told to begin in.
fn given(p: &Process) -> Option<String> {
    let all = words(&p.line);
    let at = all.iter().position(|a| ["-workingdirectory", "-wd", "--cd"].contains(&a.to_lowercase().as_str()))?;
    all.get(at + 1).filter(|f| absolute(f)).cloned()
}

#[cfg(test)]
mod tests {
    use super::super::found;
    use super::super::tests::{disk, process, window, NODE, POWER};
    use super::*;

    fn as_typed(exe: &str, line: &str) -> (String, Shell) {
        let t = typed(&process(1, 0, exe, line));
        (t.line, t.shell)
    }
    #[test]
    fn a_command_is_written_as_somebody_types_it() {
        for (exe, line, want, shell) in [
            (NODE, r#""C:\Program Files\nodejs\node.exe" "C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js" run dev -- --port 3000"#, "npm run dev -- --port 3000", Shell::Cmd),
            (NODE, r#"node C:\Users\a\AppData\Roaming\npm\node_modules\pnpm\bin\pnpm.cjs dev"#, "pnpm dev", Shell::Cmd),
            (NODE, "node  server.js", "node server.js", Shell::PowerShell),
            (r"C:\Python\python.exe", r#""C:\Python\python.exe" "my app.py""#, r#"python "my app.py""#, Shell::PowerShell),
            // Without its environment it would be another one.
            (r"C:\shop\.venv\Scripts\python.exe", "python manage.py runserver", r"C:\shop\.venv\Scripts\python.exe manage.py runserver", Shell::None),
            (r"C:\Tools\db.exe", "db --data x", r"C:\Tools\db.exe --data x", Shell::None),
            // A shell would make something else of it.
            (r"C:\Python\python.exe", r#"C:\Python\python.exe a.py "$x & y""#, r#"C:\Python\python.exe a.py "$x & y""#, Shell::None),
            (r"C:\Windows\System32\cmd.exe", r#"cmd.exe /d /s /c "vite --host""#, "vite --host", Shell::Cmd),
        ] {
            assert_eq!(as_typed(exe, line), (want.to_string(), shell), "{line}");
        }
    }
    #[test]
    fn a_shell_for_one_command_is_no_place_to_type() {
        let p = |exe: &str, line: &str| waits(&process(1, 0, exe, line));
        for (exe, line) in [
            (POWER, "powershell.exe"),
            (POWER, "powershell -NoLogo -ExecutionPolicy Bypass"),
            (POWER, r#"powershell.exe -noexit -command "try { . 'C:\x\shellIntegration.ps1' } catch {}""#),
            ("cmd.exe", "cmd.exe"),
            ("cmd.exe", "cmd /k setup.bat"),
            ("bash.exe", r#"bash.exe --init-file "C:\x\shellIntegration-bash.sh""#),
            ("wsl.exe", "wsl -d Ubuntu"),
        ] {
            assert!(p(exe, line), "{line}");
        }
        for (exe, line) in
            [(POWER, "powershell -NoProfile -Command ls"), (POWER, "powershell a.ps1"), (POWER, "powershell -File a.ps1"), ("cmd.exe", "cmd /d /s /c vite"), ("bash.exe", "bash -c ls"), (NODE, "node")]
        {
            assert!(!p(exe, line), "{line}");
        }
    }
    #[test]
    fn what_an_editor_starts_for_itself_is_not_taken() {
        let code = r"C:\Apps\Code.exe";
        let raw = Raw {
            windows: vec![window(code, "shop - Visual Studio Code", 2)],
            processes: vec![
                process(2, 1, code, "code"),
                process(3, 2, code, "code --type=utility"),
                process(4, 3, NODE, "node tsserver.js"),
                process(5, 3, "cmd.exe", "cmd.exe /d /s /c eslint"),
                process(6, 3, POWER, "powershell.exe -noexit -command x"),
                process(7, 6, r"C:\x\cargo.exe", "cargo run"),
                // Its parent is gone, and somebody else has the number.
                Process { since: 1, ..process(8, 6, NODE, "node old.js") },
            ],
            editors: vec![("code".into(), Opened::Here(r"C:\shop".into()))],
            ..Default::default()
        };
        let all: Vec<String> = found(&raw, &|p| disk(p) || p == r"C:\shop\Cargo.toml").items.iter().map(|i| format!("{} {:?}", i.step.whole(), i.step.folder)).collect();
        assert_eq!(all, [r"code -n C:\shop None", r#"cargo run Some("C:\\shop")"#]);
    }
    #[test]
    fn a_console_that_is_a_program_is_that_program() {
        let py = r"C:\Python\python.exe";
        let raw = Raw {
            windows: vec![Window { console: true, ..window(py, py, 5) }, Window { console: true, ..window("cmd.exe", r"C:\shop", 6) }],
            processes: vec![process(5, 1, py, r#"python "C:\shop\manage.py" runserver"#), process(6, 1, r"C:\Windows\System32\cmd.exe", "cmd.exe")],
            ..Default::default()
        };
        let f = found(&raw, &disk);
        let all: Vec<(String, Option<&str>)> = f.items.iter().map(|i| (i.step.whole(), i.step.folder.as_deref())).collect();
        assert_eq!(all, [(r"python C:\shop\manage.py runserver".to_string(), Some(r"C:\shop")), (r"C:\Windows\System32\cmd.exe".into(), Some(r"C:\shop"))]);
    }
    #[test]
    fn a_folder_is_only_taken_if_it_is_the_only_one() {
        let t = typed(&process(1, 0, r"C:\Python\python.exe", "python manage.py runserver"));
        let projects = |all: &[&str]| all.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let has = |p: &str| [r"C:\a\manage.py", r"C:\b\manage.py", r"C:\c"].contains(&p);
        assert_eq!(folder(&t, &[], &[], &projects(&[r"C:\a", r"C:\c"]), &has), Some((r"C:\a".into(), false)));
        assert_eq!(folder(&t, &[], &[], &projects(&[r"C:\a", r"C:\b"]), &has), None);
        assert_eq!(folder(&t, &[], &[], &projects(&[]), &has), None);
    }
    #[test]
    fn a_title_can_be_a_path() {
        let has = |p: &str| [r"C:\shop", r"C:\my shop - old", r"C:\shop\a.txt", r"D:\"].contains(&p);
        for (title, path) in [
            (r"C:\shop", Some(r"C:\shop")),
            (r"Administrator: C:\shop", Some(r"C:\shop")),
            (r"*C:\shop\a.txt - Notepad++", Some(r"C:\shop\a.txt")),
            (r"C:\my shop - old - Notepad++", Some(r"C:\my shop - old")),
            ("MINGW64:/c/shop", Some(r"C:\shop")),
            ("MINGW64:/d", Some(r"D:\")),
            ("Windows PowerShell", None),
            (r"C:\gone", None),
            ("", None),
            ("été: C", None),
        ] {
            assert_eq!(path_in(title, &has).as_deref(), path, "{title}");
        }
    }
    #[test]
    fn the_port_is_the_one_a_page_would_ask() {
        assert_eq!(port(vec![9229, 24678, 5173], "vite", &[]), Some(5173));
        assert_eq!(port(vec![3000, 4000], "x --port 4000", &[]), Some(4000));
        assert_eq!(port(vec![3000, 4000, 4000], "x", &[4000]), Some(4000));
        assert_eq!((port(vec![50001], "x", &[]), port(vec![], "3000", &[3000])), (None, None));
    }
    #[test]
    fn an_editor_knows_its_own_windows() {
        let all = opened(
            r#"{"windowsState":{"openedWindows":[{"folder":"file:///c%3A/shop"},{"workspaceIdentifier":{"id":"1","configURIPath":"file:///c%3A/w/All.code-workspace"}},
            {"folder":"vscode-remote://wsl%2Bubuntu/home/a/api"},{"backupPath":"x"},{"folder":"vscode-remote://a\" --x"}],"lastActiveWindow":{"folder":"file:///c%3A/shop"}}}"#,
        );
        assert_eq!(all, [Opened::Here(r"C:\shop".into()), Opened::Here(r"C:\w\All.code-workspace".into()), Opened::Away("vscode-remote://wsl%2Bubuntu/home/a/api".into())]);
        for no in ["", "{}", "[]", r#"{"windowsState":7}"#] {
            assert!(opened(no).is_empty());
        }
        let raw = Raw {
            windows: ["● a.py - shop - Visual Studio Code", "All (Workspace) - Visual Studio Code", "api [WSL: Ubuntu] - Visual Studio Code", "Welcome - Visual Studio Code"]
                .iter()
                .map(|t| window("Code.exe", t, 2))
                .collect(),
            editors: all.iter().map(|o| ("code".to_string(), o.clone())).collect(),
            ..Default::default()
        };
        let p = projects(&raw);
        assert_eq!(p.iter().map(|p| p.as_ref().map(|p| (&p.0, p.1))).collect::<Vec<_>>(), [Some((&all[0], true)), Some((&all[1], true)), Some((&all[2], true)), None]);
    }
}
