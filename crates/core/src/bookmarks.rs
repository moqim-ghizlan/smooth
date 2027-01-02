//! Bookmarks as Chromium keeps them, and finding one of them. Only what opens a page is taken: a bookmark can also be a
//! small program, a file or an address that starts another program.
use crate::search;
use serde::Deserialize;
use std::collections::HashSet;
use std::rc::Rc;

/// More than that is no list anybody goes through.
const MOST: usize = 20_000;
const LONGEST: usize = 2000;
const NAME: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub name: String,
    pub url: String,
    /// The one it is in; empty for those of the bar itself.
    pub folder: String,
    /// Name, folder and site the way they are compared. There can be thousands to look through with every key.
    plain: String,
}
impl Bookmark {
    fn new(name: String, url: String, folder: String) -> Self {
        let mut b = Self { name, url, folder, plain: String::new() };
        if b.name.is_empty() {
            b.name = b.site().into();
        }
        b.plain = search::plain(&format!("{}\n{}\n{}", b.name, b.folder, b.site()));
        b
    }
    /// The name of the site. The rest of an address can hold what nobody else should see.
    pub fn site(&self) -> &str {
        host(&self.url).map_or("", |h| h.strip_prefix("www.").unwrap_or(h))
    }
    /// What it is known by when two are compared.
    fn key(&self) -> String {
        let url = self.url.trim_end_matches('/');
        let end = url.find("://").map_or(0, |i| i + 3);
        let end = url[end..].find(['/', '?', '#']).map_or(url.len(), |i| end + i);
        url[..end].to_ascii_lowercase() + &url[end..]
    }
}

/// The one of an address that opens a page; `None` for everything else.
fn host(url: &str) -> Option<&str> {
    let rest = ["https://", "http://"].iter().find_map(|s| url.get(..s.len()).filter(|u| u.eq_ignore_ascii_case(s)).map(|_| &url[s.len()..]))?;
    // What stands before an `@` is a name to sign in with, and can look like another site.
    let host = rest.split(['/', '\\', '?', '#']).next()?.rsplit('@').next()?;
    (!host.is_empty() && !host.starts_with(':') && url.len() <= LONGEST && !url.contains(|c: char| c.is_whitespace() || c.is_control())).then_some(host)
}
/// On one line, without the signs that turn the direction of what follows.
fn clean(name: &str) -> String {
    let c = name.chars().filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).map(|c| if c.is_control() { ' ' } else { c });
    let name: String = c.take(4 * NAME).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.chars().take(NAME).collect::<String>().trim_end().into()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct File {
    roots: Roots,
}
/// There are numbers among them as well, so they are named.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Roots {
    bookmark_bar: Node,
    other: Node,
    synced: Node,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Node {
    name: String,
    url: String,
    children: Vec<Node>,
}

/// What can be opened in such a file, in its order; `None` when it is not one.
pub fn read(text: &str) -> Option<Vec<Bookmark>> {
    let r = serde_json::from_str::<File>(text).ok()?.roots;
    let top: Rc<str> = "".into();
    let mut left: Vec<(Node, Rc<str>)> = [r.synced, r.other, r.bookmark_bar].into_iter().flat_map(|n| n.children.into_iter().rev()).map(|n| (n, top.clone())).collect();
    let mut out = vec![];
    while let Some((n, folder)) = left.pop() {
        if out.len() >= MOST {
            break;
        }
        if n.url.is_empty() {
            let name: Rc<str> = clean(&n.name).into();
            left.extend(n.children.into_iter().rev().map(|c| (c, name.clone())));
        } else if host(&n.url).is_some() {
            out.push(Bookmark::new(clean(&n.name), n.url, folder.to_string()));
        }
    }
    Some(out)
}
/// Those of several files as one list. An address is there once, under the name it has first.
pub fn together(files: impl IntoIterator<Item = Vec<Bookmark>>) -> Vec<Bookmark> {
    let mut seen = HashSet::new();
    files.into_iter().flatten().filter(|b| seen.insert(b.key())).take(MOST).collect()
}

/// The best few for what was typed, with their points.
pub fn find<'a>(all: &'a [Bookmark], query: &str) -> Vec<(i32, &'a Bookmark)> {
    const SHOWN: usize = 5;
    let (letters, words) = (query.trim().chars().count(), query.split_whitespace().count() as i32);
    if letters < 2 {
        return vec![];
    }
    let typed = search::plain(query);
    let points = |b: &Bookmark| {
        if !typed.split_whitespace().all(|w| b.plain.contains(w)) {
            return None;
        }
        // More than letters here and there: there can be thousands.
        let name = search::score_exact(query, &b.name).filter(|s| *s > 230 * words);
        // An app is hardly ever called just like a site, and is still meant first.
        let name = name.map(|s| s.min(820 * words) - 50);
        name.or_else(|| (letters > 2).then_some(120))
    };
    let mut found: Vec<_> = all.iter().filter_map(|b| Some((points(b)?, b))).collect();
    found.sort_by_key(|(s, b)| (-s, b.name.len()));
    found.truncate(SHOWN);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    fn page(name: &str, url: &str) -> String {
        serde_json::json!({ "type": "url", "name": name, "url": url, "date_added": "13", "meta_info": { "a": "b" } }).to_string()
    }
    fn folder(name: &str, inside: &str) -> String {
        format!(r#"{{"type":"folder","name":"{name}","children":[{inside}]}}"#)
    }
    fn file(bar: &str) -> String {
        format!(
            r#"{{"checksum":"x","roots":{{"bookmark_bar":{},"other":{},"synced":{},"sync_transaction_version":"7"}},"version":1}}"#,
            folder("Bar", bar),
            folder("Other", &page("Elsewhere", "https://b.org/")),
            folder("Phone", "")
        )
    }
    fn one(name: &str, url: &str) -> Option<Bookmark> {
        let all = read(&file(&page(name, url))).unwrap();
        (all.len() == 2).then(|| all[0].clone())
    }
    #[test]
    fn a_file_is_read_in_its_order() {
        let deep = ["E", "D", "C", "B", "A"].iter().fold(page("Tart", "https://cake.com/tart"), |inside, f| folder(f, &inside));
        let all = read(&file(&[page("Taxes", "https://www.taxes.gov/"), deep, page("Code", "https://github.com")].join(","))).unwrap();
        let all: Vec<_> = all.iter().map(|b| (b.name.as_str(), b.folder.as_str(), b.site())).collect();
        assert_eq!(all, [("Taxes", "", "taxes.gov"), ("Tart", "E", "cake.com"), ("Code", "", "github.com"), ("Elsewhere", "", "b.org")]);
    }
    #[test]
    fn only_pages_are_taken() {
        for url in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            " javascript:alert(1)",
            " https://a.org",
            "file:///C:/",
            "chrome://settings",
            "data:text/html,x",
            "ms-settings:",
            r"\\server\share",
            "https:",
            "https://",
            "https:///x",
            "http://:80",
            "https://a.org/\nx",
            "calc.exe",
            "é",
        ] {
            assert_eq!(one("x", url), None, "{url}");
        }
        assert_eq!(one("x", "HTTPS://Example.com").unwrap().site(), "Example.com");
        assert_eq!(one("x", "https://bank.com:pass@evil.org/bank.com").unwrap().site(), "evil.org");
        assert_eq!(one("x", r"https://evil.org\@bank.com/").unwrap().site(), "evil.org");
        assert_eq!(one("x", &format!("https://a.org/{}", "x".repeat(LONGEST))), None);
    }
    #[test]
    fn names_fit_on_a_line() {
        assert_eq!(one("", "https://www.a.org/x?token=1").unwrap().name, "a.org");
        assert_eq!(one(" a\r\n\tb\u{0} ", "https://a.org").unwrap().name, "a b");
        assert_eq!(one("a\u{202e}gpj.exe", "https://a.org").unwrap().name, "agpj.exe");
        assert_eq!(one(&"😀".repeat(10_000), "https://a.org").unwrap().name, "😀".repeat(NAME));
    }
    #[test]
    fn a_broken_file_is_none() {
        for t in ["", "null", "[1]", r#"{"roots":{"bookmark_bar":{"children":[{"na"#] {
            assert_eq!(read(t), None, "{t}");
        }
        assert_eq!(read("{}"), Some(vec![]));
        // Nested deeper than anybody does.
        let deep = (0..10_000).fold(String::new(), |inside, _| folder("x", &inside));
        assert!(read(&file(&deep)).is_none());
        let many = (0..100_000).map(|i| page("x", &format!("https://a.org/{i}"))).collect::<Vec<_>>().join(",");
        assert_eq!(together(read(&file(&many))).len(), MOST);
    }
    fn list(all: &[(&str, &str, &str)]) -> Vec<Bookmark> {
        all.iter().map(|(name, url, folder)| Bookmark::new(name.to_string(), url.to_string(), folder.to_string())).collect()
    }
    #[test]
    fn an_address_is_there_once() {
        let chrome = list(&[("Mine", "https://Site.org/A/", ""), ("One", "https://a.org/?id=1", "")]);
        let edge = list(&[("Theirs", "https://site.org/A", ""), ("Two", "https://a.org/?id=2", ""), ("Small", "https://site.org/a", "")]);
        let names: Vec<_> = together([chrome, edge]).into_iter().map(|b| b.name).collect();
        assert_eq!(names, ["Mine", "One", "Two", "Small"]);
    }
    #[test]
    fn they_are_found_by_name_folder_and_site() {
        let all = list(&[
            ("Impôts – Accueil", "https://www.impots.gouv.fr/", ""),
            ("Tarte aux pommes", "https://cake.com/1", "Recettes"),
            ("Work", "https://github.com/", ""),
            ("GitHub", "https://github.com/x", ""),
        ]);
        let names = |q: &str| find(&all, q).iter().map(|f| f.1.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("impots"), ["Impôts – Accueil"]);
        assert_eq!(names("recettes tarte"), ["Tarte aux pommes"]);
        assert_eq!(names("github"), ["GitHub", "Work"]);
        assert!(names("g").is_empty() && names("  ").is_empty() && names("trt").is_empty());
        let many = list(&[("News", "https://a.org", ""); 50]);
        assert_eq!(find(&many, "news").len(), 5);
    }
    #[test]
    fn thousands_are_no_burden() {
        let many: Vec<_> =
            (0..5000).map(|i| Bookmark::new(format!("How to bake bread number {i} – The Kitchen Blog"), format!("https://www.kitchen{i}.example.com/recipes/{i}"), "Recipes to try".into())).collect();
        let t = std::time::Instant::now();
        for q in ["br", "bread", "kitchen blog", "nothing like it"] {
            find(&many, q);
        }
        let took = t.elapsed() / 4;
        println!("{took:?} for each key");
        assert!(took.as_millis() < 1000, "{took:?}");
    }
}
