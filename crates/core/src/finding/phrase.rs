//! Plain phrases, in French and English: `pdf créé en mars 2024 dans D:\work\docs`. What is not understood is named, so that somebody
//! else can be asked. Unlike in `quickadd`, all of this has been: March is the last one.
use super::{Criteria, Dated, Kind, Known, Of, Place, Span};
use crate::date::Date;
use crate::paths::{norm, Unfit};
use crate::search::plain;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phrase {
    pub criteria: Criteria,
    /// Words that mean something, but not what.
    pub unsure: Vec<String>,
    /// The phrase with `‹folder›` in the place of the path, for somebody else to read.
    pub rest: String,
    /// A folder was named that cannot be looked at, such as one on a server.
    pub unfit: Option<Unfit>,
}
pub const FOLDER: &str = "‹folder›";
const LONG: usize = 1000;

/// `day_first`: what 03/04 means. `there`: whether there is such a folder, for paths with a space in them. Only asked for drives.
pub fn read(text: &str, today: Date, day_first: bool, there: &dyn Fn(&str) -> bool) -> Phrase {
    let text: String = text.chars().take(LONG).map(|c| if matches!(c, '’' | '‘') { '\'' } else { c }).collect();
    let mut out = Phrase::default();
    out.rest = match path(&text, there) {
        Some((from, to, p)) => {
            match norm(&p) {
                Ok(p) => out.criteria.folder = Some(Place::Path(p)),
                Err(e) => out.unfit = Some(e),
            }
            format!("{} {FOLDER} {}", &text[..from], &text[to..])
        }
        None => text,
    };
    out.rest = out.rest.split_whitespace().collect::<Vec<_>>().join(" ");
    let all = tokens(&out.rest);
    Reader { all: &all, today, day_first }.go(&mut out);
    out
}

/// Where a path stands, and what it says.
fn path(t: &str, there: &dyn Fn(&str) -> bool) -> Option<(usize, usize, String)> {
    let b = t.as_bytes();
    let begins = |i: usize| {
        let drive = b[i].is_ascii_alphabetic() && b.get(i + 1) == Some(&b':') && b.get(i + 2).is_none_or(|c| b"\\/ ".contains(c));
        let server = t[i..].starts_with(r"\\");
        (drive || server) && t[..i].chars().next_back().is_none_or(|c| c.is_whitespace() || "\"'«“(".contains(c))
    };
    let from = (0..b.len()).filter(|i| t.is_char_boundary(*i)).find(|i| begins(*i))?;
    let whole = |p: &str| if p.len() == 2 { format!("{p}\\") } else { p.to_string() };
    // French quotes have a space inside them.
    let before = t[..from].trim_end();
    let close = match (t[..from].chars().next_back(), before.chars().next_back()) {
        (_, Some('«')) => Some('»'),
        (_, Some('“')) => Some('”'),
        (Some(q @ ('"' | '\'')), _) => Some(q),
        _ => None,
    };
    if let Some(close) = close {
        let to = t[from..].find(close).map_or(t.len(), |n| from + n);
        let open = before.char_indices().next_back().map_or(from, |c| c.0);
        return Some((open, (to + close.len_utf8()).min(t.len()), whole(t[from..to].trim())));
    }
    // It may have spaces in it. The longest beginning that is there counts, or else all up to a word that says something else.
    let mut ends: Vec<usize> = t[from..].char_indices().filter(|c| c.1.is_whitespace()).map(|c| from + c.0).chain([t.len()]).collect();
    ends.truncate(20);
    let bare = |to: usize| t[from..to].trim_end_matches([',', ';', '.', '?', '!', ')', ' ']);
    let drive = b[from] != b'\\';
    let real = ends.iter().rev().copied().filter(|_| drive).find(|e| norm(&whole(bare(*e))).is_ok_and(|p| there(&p)));
    let to = real.unwrap_or_else(|| {
        let next = |e: &usize| t[*e..].split_whitespace().next().is_none_or(|w| ends_path(&plain(w)));
        ends.iter().copied().find(next).unwrap_or(t.len())
    });
    let end = from + bare(to).len();
    Some((from, end, whole(bare(to))))
}
fn ends_path(w: &str) -> bool {
    const ENDS: &str = "cree crees creee creees modifie modifies modifiee modifiees change changes created made modified changed edited saved \
        depuis since avant before apres after entre between en in de du from plus more moins less over under larger smaller bigger > < >= <= \
        nomme nommes named called appele appeles qui that which avec with contenant containing hier yesterday aujourd'hui today cette ce this last et and ou or";
    ENDS.split_whitespace().any(|e| e == w)
}

struct Token {
    text: String,
    low: String,
    quoted: bool,
}
fn tokens(t: &str) -> Vec<Token> {
    let mut out = vec![];
    let mut word = |w: &str, quoted: bool| {
        let w = if quoted { w.trim() } else { w.trim_matches(|c| ",;?!()[]«»“”\"'".contains(c)).trim_end_matches(['.', ':']) };
        let low = plain(w);
        // `l'hiver`, `d'hier`
        let cut = if quoted || low == "aujourd'hui" { None } else { low.split_once('\'').filter(|(a, _)| ["l", "d", "j", "m", "s", "n", "qu", "t"].contains(a)) };
        let (text, low) = match cut {
            Some((_, rest)) => (w.split_once('\'').map_or(w, |p| p.1).to_string(), rest.to_string()),
            None => (w.to_string(), low),
        };
        if !low.is_empty() {
            out.push(Token { text, low, quoted });
        }
    };
    let mut rest = t;
    while let Some(at) = rest.find(['"', '«', '“']) {
        let open = rest[at..].chars().next().unwrap_or('"');
        let inside = at + open.len_utf8();
        let close = if open == '"' {
            '"'
        } else if open == '«' {
            '»'
        } else {
            '”'
        };
        let Some(end) = rest[inside..].find(close) else { break };
        rest[..at].split_whitespace().for_each(|w| word(w, false));
        word(&rest[inside..inside + end], true);
        rest = &rest[inside + end + close.len_utf8()..];
    }
    rest.split_whitespace().for_each(|w| word(w, false));
    out
}

const MONTHS: [&str; 12] = [
    "janvier janv jan january",
    "fevrier fevr fev february feb",
    "mars march mar",
    "avril avr april apr",
    "mai may",
    "juin june jun",
    "juillet juil july jul",
    "aout august aug",
    "septembre september sept sep",
    "octobre october oct",
    "novembre november nov",
    "decembre december dec",
];
const DAYS: [&str; 7] = ["lundi monday", "mardi tuesday", "mercredi wednesday", "jeudi thursday", "vendredi friday", "samedi saturday", "dimanche sunday"];
fn place_in(all: &[&str], w: &str) -> Option<usize> {
    all.iter().position(|l| l.split(' ').any(|x| x == w))
}
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Day,
    Week,
    Month,
    Year,
}
fn unit(w: &str) -> Option<Unit> {
    Some(match w {
        "jour" | "jours" | "day" | "days" => Unit::Day,
        "semaine" | "semaines" | "week" | "weeks" => Unit::Week,
        "mois" | "month" | "months" => Unit::Month,
        "an" | "ans" | "annee" | "annees" | "year" | "years" => Unit::Year,
        _ => return None,
    })
}
fn count(w: &str) -> Option<i32> {
    const SAID: [&str; 11] = ["", "un une one a", "deux two", "trois three", "quatre four", "cinq five", "six", "sept seven", "huit eight", "neuf nine", "dix ten"];
    let digits = (w.len() <= 3).then(|| w.parse::<u16>().ok()).flatten().map(i32::from);
    digits.or_else(|| place_in(&SAID[1..], w).map(|n| n as i32 + 1)).filter(|n| *n > 0)
}

type Days = (Date, Date);

struct Reader<'a> {
    all: &'a [Token],
    today: Date,
    day_first: bool,
}
impl Reader<'_> {
    fn low(&self, at: usize) -> &str {
        self.all.get(at).filter(|t| !t.quoted).map_or("", |t| &t.low)
    }
    fn is(&self, at: usize, one_of: &str) -> bool {
        let w = self.low(at);
        !w.is_empty() && one_of.split(' ').any(|o| o == w)
    }
    /// As many of these words as stand there.
    fn skip(&self, mut at: usize, words: &str) -> usize {
        while self.is(at, words) {
            at += 1;
        }
        at
    }

    fn go(&self, out: &mut Phrase) {
        // Which date is meant by the next one, and whether the next word belongs to the one before.
        let (mut of, mut or, mut after_word) = (None, false, false);
        let mut at = 0;
        while at < self.all.len() {
            let t = &self.all[at];
            let was_word = std::mem::take(&mut after_word);
            let joins = std::mem::take(&mut or);
            let c = &mut out.criteria;
            if t.low == plain(FOLDER) {
                at += 1;
                continue;
            }
            if t.quoted {
                add(c, vec![t.text.clone()], joins);
                (at, after_word) = (at + 1, true);
                continue;
            }
            if self.is(at, "ou or") {
                (or, after_word) = (was_word, was_word);
                at += 1;
                continue;
            }
            if let Some(o) = self.verb(at) {
                // `created or modified`
                of = Some(if of.is_some_and(|b| b != o) { Of::Either } else { o });
                at += 1;
                if self.is(at, "ou or") && self.verb(at + 1).is_some() {
                    at += 1;
                }
                continue;
            }
            if let Some((least, most, n)) = self.size(at) {
                (c.least, c.most) = (least.or(c.least), most.or(c.most));
                at += n;
                continue;
            }
            if let Some((span, n)) = self.span(at, of.is_some()) {
                if c.dates.len() < 2 {
                    c.dates.push(Dated { of: of.take().unwrap_or(Of::Either), span });
                } else {
                    out.unsure.push(t.text.clone());
                }
                at += n;
                continue;
            }
            if let Some((known, inside, n)) = self.place(at) {
                match known {
                    Some(k) if c.folder.is_none() => c.folder = Some(Place::Known(k)),
                    _ => c.inside = inside.or(c.inside.take()),
                }
                at += n;
                continue;
            }
            if self.is(at, "nomme nommes nommee nommees appele appeles appelee appelees appelle appellent intitule intitules named called titled") {
                at += 1;
                if let Some(t) = self.all.get(at) {
                    add(c, vec![t.text.clone()], false);
                    (at, after_word) = (at + 1, true);
                }
                continue;
            }
            if self.kind(at, c) || self.is(at, FILLERS) {
                at += 1;
                continue;
            }
            let bare = |t: &str| !t.chars().any(char::is_alphanumeric);
            if HINTS.split_whitespace().any(|h| h == t.low) || bare(&t.low) && "<>=".contains(t.low.chars().next().unwrap_or(' ')) {
                out.unsure.push(t.text.clone());
            } else if !bare(&t.low) {
                // `facture/invoice`. A word in the plural is also looked for without its end.
                for (i, w) in t.text.split(['/', '|']).filter(|w| !bare(w)).enumerate() {
                    let mut group = vec![w.to_string()];
                    if w.chars().count() > 4 && w.ends_with(['s', 'x']) {
                        group.push(w[..w.len() - 1].into());
                    }
                    add(c, group, joins || i > 0);
                }
                after_word = true;
            }
            at += 1;
        }
        // A word such as `created` that no date follows means something else, or something that was not understood.
        if of.is_some() && out.criteria.dates.is_empty() {
            out.unsure.extend(self.all.iter().find(|t| verb(&t.low).is_some()).map(|t| t.text.clone()));
        }
        if out.criteria.words.len() > 4 {
            out.unsure.extend(out.criteria.words.iter().filter_map(|g| g.first().cloned()));
        }
        out.criteria.words.truncate(8);
        out.unsure.truncate(20);
    }

    fn verb(&self, at: usize) -> Option<Of> {
        verb(self.low(at))
    }
    fn kind(&self, at: usize, c: &mut Criteria) -> bool {
        let w = self.low(at);
        let kind = match w {
            "document" | "documents" | "doc" | "docs" => Kind::Document,
            "tableur" | "tableurs" | "spreadsheet" | "spreadsheets" => Kind::Sheet,
            "presentation" | "presentations" | "diaporama" | "diaporamas" | "slides" | "slideshow" => Kind::Slides,
            "image" | "images" | "photo" | "photos" | "picture" | "pictures" => Kind::Picture,
            "video" | "videos" | "film" | "films" | "movie" | "movies" => Kind::Video,
            "musique" | "musiques" | "chanson" | "chansons" | "audio" | "music" | "song" | "songs" => Kind::Sound,
            "archive" | "archives" => Kind::Archive,
            "programme" | "programmes" | "program" | "programs" | "installeur" | "installer" => Kind::Program,
            "dossier" | "dossiers" | "folder" | "folders" | "repertoire" => Kind::Folder,
            _ => {
                let bare = w.trim_start_matches('*').strip_prefix('.');
                let known = ["pdf", "zip", "rar", "iso", "epub", "svg", "psd", "html", "json", "xml", "log", "ics", "ttf", "odt"];
                let ends: &[&str] = match w {
                    "word" => &["doc", "docx"],
                    "excel" => &["xls", "xlsx", "xlsm"],
                    "powerpoint" => &["ppt", "pptx"],
                    "pdfs" => &["pdf"],
                    "zips" => &["zip"],
                    _ => {
                        let all = [Kind::Document, Kind::Sheet, Kind::Slides, Kind::Picture, Kind::Video, Kind::Sound, Kind::Archive, Kind::Program];
                        // Not those that are words as well, such as `key` and `pages`.
                        let typed = known.contains(&w) || !["pages", "numbers", "key", "raw"].contains(&w) && all.iter().any(|k| k.ends().contains(&w));
                        let end = bare.filter(|e| (1..=12).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric())).or(typed.then_some(w));
                        let Some(e) = end else { return false };
                        push(&mut c.ends, e.into());
                        return true;
                    }
                };
                ends.iter().for_each(|e| push(&mut c.ends, e.to_string()));
                // `word documents` says it only once.
                c.kinds.retain(|k| *k != Kind::Document);
                return true;
            }
        };
        let said = kind == Kind::Document && !c.ends.is_empty();
        if !said && !c.kinds.contains(&kind) {
            c.kinds.push(kind);
        }
        true
    }

    /// `dans mes téléchargements`, `in the folder Clients`, `in the Clients folder`
    fn place(&self, at: usize) -> Option<(Option<Known>, Option<String>, usize)> {
        if !self.is(at, "dans in sur on sous under de from inside") {
            return None;
        }
        let i = self.skip(at + 1, "mes mon my le la les the ma un");
        let known = match self.low(i) {
            "telechargements" | "telechargement" | "downloads" | "download" => Some(Known::Downloads),
            "bureau" | "desktop" => Some(Known::Desktop),
            "documents" => Some(Known::Documents),
            "images" | "pictures" => Some(Known::Pictures),
            "videos" => Some(Known::Videos),
            "musique" | "music" => Some(Known::Music),
            _ => None,
        };
        // `from my documents` is a place, `photos de musique` is none.
        if known.is_some() && (i > at + 1 || !self.is(at, "de from sur on")) {
            return Some((known, None, self.skip(i + 1, "folder") - at));
        }
        let named = |t: &Token| !t.low.is_empty() && t.low != plain(FOLDER);
        if self.is(i, "dossier folder repertoire directory") {
            let n = self.skip(i + 1, "nomme appele named called");
            return self.all.get(n).filter(|t| named(t)).map(|t| (None, Some(t.text.clone()), n + 1 - at));
        }
        if self.is(i + 1, "folder directory") && self.is(at, "in inside from under") {
            return self.all.get(i).filter(|t| named(t)).map(|t| (None, Some(t.text.clone()), i + 2 - at));
        }
        None
    }

    /// The least, the most, and how many words that took.
    fn size(&self, at: usize) -> Option<(Option<u64>, Option<u64>, usize)> {
        let two = |a: &str, b: &str| self.is(at, a) && self.is(at + 1, b);
        let (more, mut i) = if two("plus superieur superieurs superieure superieures more larger bigger greater", "de a que than") {
            (true, at + 2)
        } else if two("moins inferieur inferieurs inferieure inferieures less smaller", "de a que than") {
            (false, at + 2)
        } else if self.is(at, "over > >=") {
            (true, at + 1)
        } else if self.is(at, "under < <=") {
            (false, at + 1)
        } else {
            let sign = self.low(at).chars().next().filter(|c| "<>".contains(*c))?;
            let rest = self.low(at).trim_start_matches(['<', '>', '=']);
            let (n, used) = self.amount(rest, at + 1)?;
            return Some(if sign == '>' { (Some(n), None, 1 + used) } else { (None, Some(n), 1 + used) });
        };
        i = self.skip(i, "= a");
        let (n, used) = self.amount(self.low(i), i + 1)?;
        let all = i + 1 + used - at;
        Some(if more { (Some(n), None, all) } else { (None, Some(n), all) })
    }
    /// `10`, `1,5` or `10mo`, with the unit in the next word if it is not there.
    fn amount(&self, w: &str, next: usize) -> Option<(u64, usize)> {
        let cut = w.find(|c: char| !(c.is_ascii_digit() || ".,".contains(c))).unwrap_or(w.len());
        let n: f64 = w[..cut].replace(',', ".").parse().ok().filter(|n| (0.0..1e9).contains(n))?;
        let (name, used) = if cut < w.len() { (&w[cut..], 0) } else { (self.low(next), 1) };
        let by = match name {
            "o" | "octet" | "octets" | "b" | "byte" | "bytes" => 0,
            "ko" | "kb" | "k" => 1,
            "mo" | "mb" | "m" | "megas" | "mega" => 2,
            "go" | "gb" | "g" | "gigas" | "giga" => 3,
            "to" | "tb" => 4,
            _ => return None,
        };
        Some(((n * 1024f64.powi(by)).min(1e18) as u64, used))
    }

    /// `said`: after `created` even a word that could be something else is a date.
    fn span(&self, at: usize, said: bool) -> Option<(Span, usize)> {
        let day = self.today;
        let between = |(from, to): Days| Some(Span { from: Some(from), to: Some(to) });
        let found = |s: Option<Span>, end: usize| s.map(|s| (s, end - at));
        // `entre mars et mai 2024`, `du 3 au 5 mars`, `from March to May`
        if self.is(at, "entre between du de from") {
            let i = self.skip(at + 1, "le les the");
            if let Some((a, n)) = self.days(i, true) {
                if self.is(i + n, "et and au a to jusqu'au") {
                    let j = self.skip(i + n + 1, "le les the");
                    if let Some((b, m)) = self.days(j, true) {
                        // The year behind the second is meant for both.
                        let a = if a.0 > b.1 || self.alone(i, n) && !self.alone(j, m) { like(a, b) } else { a };
                        return found(if a.0 <= b.1 { between((a.0, b.1)) } else { between((b.0, a.1)) }, j + m);
                    }
                }
                // `du 3 au 5 mars`
            } else if let (Some(d), true) = (self.day_number(i), self.is(i + 1, "et and au a to")) {
                let j = self.skip(i + 2, "le the");
                if let Some((b, m)) = self.days(j, true).filter(|(b, _)| b.0 == b.1 && d <= b.0.d) {
                    return found(between((Date { d, ..b.0 }, b.1)), j + m);
                }
            }
        }
        // `les 7 derniers jours`, `the last 7 days`, `depuis 3 jours`
        let i = self.skip(at, "les the au cours des ces dans during in over");
        let (from, n, u) = if self.is(i, "last past") {
            (i, count(self.low(i + 1)), unit(self.low(i + 2)).map(|u| (u, i + 3)))
        } else if self.is(i + 1, "derniers dernieres") {
            (i, count(self.low(i)), unit(self.low(i + 2)).map(|u| (u, i + 3)))
        } else if self.is(at, "depuis since") {
            (at, count(self.low(at + 1)), unit(self.low(at + 2)).map(|u| (u, at + 3)))
        } else {
            (at, None, None)
        };
        if let (true, Some(n), Some((u, end))) = (from >= at, n, u) {
            return found(Some(Span { from: Some(back(day, n, u)), to: Some(day) }), end);
        }
        // What goes on from a day, or up to it.
        let edges = [("depuis since", 0), ("apres after", 1), ("avant before", 2), ("until jusqu'a jusqu'au jusqu'en jusque", 3)];
        if let Some((_, how)) = edges.iter().find(|(w, _)| self.is(at, w)) {
            let i = self.skip(at + 1, "le la les the en in a au debut");
            let ((a, b), n) = self.days(i, true)?;
            let s = match how {
                0 => Span { from: Some(a), to: None },
                1 => Span { from: Some(b.add(1)), to: None },
                2 => Span { from: None, to: Some(a.add(-1)) },
                _ => Span { from: None, to: Some(b) },
            };
            return found(Some(s), i + n);
        }
        // `il y a 3 jours`, `3 days ago`
        let ago = if self.is(at, "il") && self.is(at + 1, "y") && self.is(at + 2, "a") { Some((at + 3, 0)) } else { self.is(at + 2, "ago").then_some((at, 1)) };
        if let Some((i, more)) = ago {
            if let (Some(n), Some(u)) = (count(self.low(i)), unit(self.low(i + 1))) {
                let d = back(day, n, u);
                let s = match u {
                    Unit::Day => (d, d),
                    Unit::Week => (d.week_start(0), d.week_start(0).add(6)),
                    Unit::Month => month(d.y, d.m),
                    Unit::Year => (Date::new(d.y, 1, 1), Date::new(d.y, 12, 31)),
                };
                return found(between(s), i + 2 + more);
            }
        }
        let i = self.skip(at, "en in le la du de of from on au the datant date d' cette ce this ces");
        // `this week` needs its first word.
        for i in [i, at] {
            if let Some((s, n)) = self.days(i, said || i > at) {
                return found(between(s), i + n);
            }
        }
        None
    }

    /// One date, as the days it stands for. `sure`: a mere month or year is one, too.
    fn days(&self, at: usize, sure: bool) -> Option<(Days, usize)> {
        let day = self.today;
        let w = self.low(at);
        let one = |d: Date, n: usize| Some(((d, d), n));
        match w {
            "aujourd'hui" | "today" => return one(day, 1),
            "hier" | "yesterday" => return one(day.add(-1), 1),
            "avant-hier" => return one(day.add(-2), 1),
            _ => {}
        }
        let whole = |u: Unit, d: Date| match u {
            Unit::Day => (d, d),
            Unit::Week => (d.week_start(0), d.week_start(0).add(6)),
            Unit::Month => month(d.y, d.m),
            Unit::Year => (Date::new(d.y, 1, 1), Date::new(d.y, 12, 31)),
        };
        if let (true, Some(u)) = (self.is(at, "cette ce this"), unit(self.low(at + 1)).filter(|u| *u != Unit::Day)) {
            let passed = self.is(at + 2, "passe passee derniere dernier");
            return Some((whole(u, if passed { back(day, 1, u) } else { day }), 2 + usize::from(passed)));
        }
        if let (true, Some(u)) = (self.is(at, "last"), unit(self.low(at + 1)).filter(|u| *u != Unit::Day)) {
            return Some((whole(u, back(day, 1, u)), 2));
        }
        if let (Some(u), true) = (unit(w).filter(|u| *u != Unit::Day), self.is(at + 1, "dernier derniere passe passee")) {
            return Some((whole(u, back(day, 1, u)), 2));
        }
        let last = self.is(at, "last");
        if let Some(n) = place_in(&DAYS, self.low(at + usize::from(last))) {
            let passed = self.is(at + 1, "dernier passe");
            let mut ago = (day.weekday() + 7 - n) % 7;
            if ago == 0 && (last || passed) {
                ago = 7;
            }
            return (last || passed || sure).then(|| one(day.add(-(ago as i64)), 1 + usize::from(last || passed))).flatten();
        }
        // `12 mars 2024`, `mars 2024`, `March 12, 2024`
        let m = |i: usize| place_in(&MONTHS, self.low(i)).map(|m| m as u8 + 1);
        if let (Some(d), true) = (self.day_number(at), self.is(at + 1, "of") || m(at + 1).is_some()) {
            let i = at + 1 + usize::from(self.is(at + 1, "of"));
            let y = self.year(i + 1);
            let date = self.past(y, m(i)?, d)?;
            return one(date, i + 1 + usize::from(y.is_some()) - at);
        }
        if let Some(m) = m(at) {
            if let Some(d) = self.day_number(at + 1) {
                let y = self.year(at + 2);
                return one(self.past(y, m, d)?, 2 + usize::from(y.is_some()));
            }
            let y = self.year(at + 1);
            if y.is_some() || sure {
                let first = self.past(y, m, 1)?;
                return Some((month(first.y, m), 1 + usize::from(y.is_some())));
            }
            return None;
        }
        if let Some(y) = self.year(at).filter(|_| sure) {
            return Some(((Date::new(y, 1, 1), Date::new(y, 12, 31)), 1));
        }
        self.figures(w).map(|d| (d, 1))
    }
    /// Whether it is a month or a day without its year.
    fn alone(&self, at: usize, n: usize) -> bool {
        let named = (at..at + n).any(|i| place_in(&MONTHS, self.low(i)).is_some());
        named && !(at..at + n).any(|i| self.year(i).is_some())
    }
    fn year(&self, at: usize) -> Option<i32> {
        let w = self.low(at);
        (w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit())).then(|| w.parse().ok()).flatten().filter(|y| (1970..=self.today.y + 1).contains(y))
    }
    fn day_number(&self, at: usize) -> Option<u8> {
        let w = self.low(at);
        let w = ["er", "st", "nd", "rd", "th"].iter().find_map(|e| w.strip_suffix(e)).unwrap_or(w);
        (w.len() <= 2 && w.bytes().all(|b| b.is_ascii_digit())).then(|| w.parse().ok()).flatten().filter(|d| (1..=31).contains(d))
    }
    /// Without a year it is the last one there was.
    fn past(&self, y: Option<i32>, m: u8, d: u8) -> Option<Date> {
        let valid = |y| Some(Date::new(y, m, d)).filter(|x| (1..=12).contains(&m) && d >= 1 && d <= x.month_len());
        match y {
            Some(y) => valid(y),
            None => (0..8).map(|n| self.today.y - n).filter_map(valid).find(|x| *x <= self.today),
        }
    }
    /// `12/03/2024`, `2024-03-12`, `03/2024`, `2024-03`, `12/03`
    fn figures(&self, w: &str) -> Option<Days> {
        let parts: Vec<&str> = w.split(['/', '-', '.']).collect();
        if !(2..=3).contains(&parts.len()) || !parts.iter().all(|p| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let n: Vec<i32> = parts.iter().filter_map(|p| p.parse().ok()).collect();
        let small = |i: usize| (parts[i].len() <= 2).then(|| n[i] as u8);
        let year = |i: usize| match parts[i].len() {
            4 => Some(n[i]).filter(|y| (1970..=self.today.y + 1).contains(y)),
            2 if i == 2 => Some(2000 + n[i]).filter(|y| *y <= self.today.y + 1),
            _ => None,
        };
        let one = |d: Date| (d, d);
        let order = |a: u8, b: u8| if self.day_first { (b, a) } else { (a, b) };
        if parts.len() == 3 {
            if parts[0].len() == 4 {
                return self.past(Some(year(0)?), small(1)?, small(2)?).map(one);
            }
            let (m, d) = order(small(0)?, small(1)?);
            return self.past(Some(year(2)?), m, d).map(one);
        }
        if let Some(y) = year(0) {
            return self.past(Some(y), small(1)?, 1).map(|d| month(d.y, d.m));
        }
        if let Some(y) = year(1) {
            return self.past(Some(y), small(0)?, 1).map(|d| month(d.y, d.m));
        }
        if !w.contains('/') {
            return None;
        }
        let (m, d) = order(small(0)?, small(1)?);
        self.past(None, m, d).map(one)
    }
}
fn verb(w: &str) -> Option<Of> {
    Some(match w {
        "cree" | "crees" | "creee" | "creees" | "created" | "made" | "telecharge" | "telecharges" | "telechargee" | "telechargees" | "downloaded" => Of::Made,
        "modifie" | "modifies" | "modifiee" | "modifiees" | "modified" | "changed" | "edited" | "change" | "changes" | "enregistre" | "enregistres" | "saved" => Of::Changed,
        _ => return None,
    })
}
fn month(y: i32, m: u8) -> Days {
    let first = Date::new(y, m, 1);
    (first, Date::new(y, m, first.month_len()))
}
fn back(d: Date, n: i32, u: Unit) -> Date {
    match u {
        Unit::Day => d.add(-i64::from(n)),
        Unit::Week => d.add(-7 * i64::from(n)),
        Unit::Month => d.add_months(-n),
        Unit::Year => d.add_months(-12 * n),
    }
}
/// The same days in the year of the other, or in the one before if that would be later.
fn like(a: Days, b: Days) -> Days {
    let to = |y: i32| {
        let set = |d: Date| {
            let d = Date { y, ..d };
            Date { d: d.d.min(d.month_len()), ..d }
        };
        (set(a.0), set(a.1))
    };
    Some(to(b.0.y)).filter(|a| a.0 <= b.1).unwrap_or_else(|| to(b.0.y - 1))
}
fn push(all: &mut Vec<String>, w: String) {
    if !all.contains(&w) && all.len() < 20 {
        all.push(w);
    }
}
fn add(c: &mut Criteria, words: Vec<String>, to_last: bool) {
    match c.words.last_mut().filter(|_| to_last) {
        Some(g) => words.into_iter().for_each(|w| push(g, w)),
        None => c.words.push(words),
    }
}
/// What says nothing about a file.
const FILLERS: &str = "le la les un une des du de d l mon ma mes ce cet cette ces au aux a et en sur dans par pour avec son sa ses leur \
the an my any some all of in on with at by for and is are was were me i to that which \
fichier fichiers file files trouve trouver trouve-moi cherche chercher cherche-moi recherche rechercher montre montrer montre-moi affiche liste \
find search show list look looking get tous toutes tout toute qui que dont est sont ou' \
contenant contient contiennent containing contains pc ordinateur computer moi svp please stp";
/// What means something that is not understood here, and is no part of a name.
const HINTS: &str = "dernier derniere derniers dernieres recent recents recente recentes recemment latest newest oldest last recently vieux vieille ancien ancienne anciens anciennes old \
avant apres before after depuis since pendant during entre between vers environ about around autour jusqu'a until \
sans without pas not sauf except ni hiver printemps ete automne winter spring summer autumn noel christmas vacances matin soir nuit morning evening night weekend week-end \
semaine mois annee jours week month year days lundi mardi mercredi jeudi vendredi samedi dimanche monday tuesday wednesday thursday friday saturday sunday \
gros grosse grosses grand grands grande grandes lourd lourds petit petits petite petites big bigger biggest large largest small smallest heavy \
plus moins more less than il y envoye envoyee envoyes envoyees recu recue recus recues sent received ecrit ecrite written wrote ai as avait j'ai tu je nous you we had have \
parle parlent parlant concernant probablement peut-etre maybe probably quand when";

#[cfg(test)]
mod tests {
    use super::*;

    /// Saturday.
    const TODAY: Date = Date { y: 2027, m: 1, d: 2 };
    fn p(t: &str) -> Phrase {
        read(t, TODAY, true, &|_| false)
    }
    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }
    /// The only date of a phrase that is understood as a whole.
    fn when(t: &str) -> (Of, String) {
        let r = p(t);
        assert!(r.unsure.is_empty() && r.criteria.dates.len() == 1, "{t}: {r:?}");
        let x = r.criteria.dates[0];
        let key = |d: Option<Date>| d.map_or(String::new(), |d| d.key());
        (x.of, format!("{}..{}", key(x.span.from), key(x.span.to)))
    }
    #[test]
    fn what_the_user_wrote_first() {
        for t in [
            r"pdf créé en mars 2024 dans D:\work\docs",
            "pdf créé en mars 2024 dans D://work/docs",
            r"Trouve les PDF créés en mars 2024 dans « D:\work\docs »",
            "find pdfs created in March 2024 in D:/work/docs",
        ] {
            let r = p(t);
            let span = Span { from: Some(d("2024-03-01")), to: Some(d("2024-03-31")) };
            let want = Criteria { ends: vec!["pdf".into()], dates: vec![Dated { of: Of::Made, span }], folder: Some(Place::Path(r"D:\work\docs".into())), ..Default::default() };
            assert_eq!((r.criteria, r.unsure), (want, vec![]), "{t}");
            assert!(!r.rest.contains("work"), "{}", r.rest);
        }
    }
    #[test]
    fn dates() {
        use Of::*;
        for (t, of, span) in [
            ("modifié hier", Changed, "2027-01-01..2027-01-01"),
            ("photos d'hier", Either, "2027-01-01..2027-01-01"),
            ("créé aujourd’hui", Made, "2027-01-02..2027-01-02"),
            ("en 2024", Either, "2024-01-01..2024-12-31"),
            ("créés en mars", Made, "2026-03-01..2026-03-31"),
            ("le 12 mars 2024", Either, "2024-03-12..2024-03-12"),
            ("March 12, 2024", Either, "2024-03-12..2024-03-12"),
            ("12th of March 2024", Either, "2024-03-12..2024-03-12"),
            ("created on 12/03/2024", Made, "2024-03-12..2024-03-12"),
            ("2024-03-12", Either, "2024-03-12..2024-03-12"),
            ("en 03/2024", Either, "2024-03-01..2024-03-31"),
            ("cette semaine", Either, "2026-12-28..2027-01-03"),
            ("la semaine dernière", Either, "2026-12-21..2026-12-27"),
            ("le mois dernier", Either, "2026-12-01..2026-12-31"),
            ("modified last month", Changed, "2026-12-01..2026-12-31"),
            ("l'année dernière", Either, "2026-01-01..2026-12-31"),
            ("this year", Either, "2027-01-01..2027-12-31"),
            ("il y a 3 jours", Either, "2026-12-30..2026-12-30"),
            ("modified 2 weeks ago", Changed, "2026-12-14..2026-12-20"),
            ("il y a deux mois", Either, "2026-11-01..2026-11-30"),
            ("les 7 derniers jours", Either, "2026-12-26..2027-01-02"),
            ("in the last 3 months", Either, "2026-10-02..2027-01-02"),
            ("depuis 3 jours", Either, "2026-12-30..2027-01-02"),
            ("depuis lundi", Either, "2026-12-28.."),
            ("lundi dernier", Either, "2026-12-28..2026-12-28"),
            ("créé avant le 12/03/2024", Made, "..2024-03-11"),
            ("before 2020", Either, "..2019-12-31"),
            ("après mars 2024", Either, "2024-04-01.."),
            ("jusqu'en 2020", Either, "..2020-12-31"),
            ("entre mars et mai 2024", Either, "2024-03-01..2024-05-31"),
            ("between November and February", Either, "2025-11-01..2026-02-28"),
            ("du 3 au 5 mars 2024", Either, "2024-03-03..2024-03-05"),
            ("de 2020 à 2022", Either, "2020-01-01..2022-12-31"),
            ("créé ou modifié en 2024", Either, "2024-01-01..2024-12-31"),
        ] {
            assert_eq!(when(t), (of, span.into()), "{t}");
        }
        let us = read("before 12/03/2024", TODAY, false, &|_| false);
        assert_eq!(us.criteria.dates[0].span.to, Some(d("2024-12-02")));
        let two = p("created in 2024 and modified yesterday").criteria.dates;
        assert_eq!(two.iter().map(|d| d.of).collect::<Vec<_>>(), [Made, Changed]);
    }
    #[test]
    fn words_kinds_and_sizes() {
        let c = |t: &str| {
            let r = p(t);
            assert!(r.unsure.is_empty(), "{t}: {r:?}");
            r.criteria
        };
        let w = |c: &Criteria| c.words.iter().map(|g| g.join("|")).collect::<Vec<_>>().join(" ");
        assert_eq!(w(&c("factures ou invoice edf")), "factures|facture|invoice edf");
        assert_eq!(w(&c("facture/invoice \"rapport final\"")), "facture|invoice rapport final");
        assert_eq!(w(&c("le fichier nommé pdf")), "pdf");
        assert_eq!(w(&c("rapport 2024")), "rapport 2024", "a year on its own may be in the name");
        let x = c("photos et vidéos de plus de 10 Mo");
        assert_eq!((x.kinds, x.least, x.most, x.words.len()), (vec![Kind::Picture, Kind::Video], Some(10 << 20), None, 0));
        let x = c("word documents smaller than 1,5mb and >2 KB");
        assert_eq!((x.ends.as_slice(), x.kinds.len(), x.most, x.least), (&["doc".into(), "docx".into()][..], 0, Some(1_572_864), Some(2048)));
        assert_eq!(c("*.PSD .blend").ends, ["psd", "blend"]);
    }
    #[test]
    fn places() {
        let c = |t: &str| {
            let r = p(t);
            (r.criteria.folder, r.criteria.inside, r.criteria.words.len(), r.unfit)
        };
        let path = |p: &str| Some(Place::Path(p.into()));
        assert_eq!(c("pdf dans mes téléchargements"), (Some(Place::Known(Known::Downloads)), None, 0, None));
        assert_eq!(c("images on my desktop"), (Some(Place::Known(Known::Desktop)), None, 0, None));
        assert_eq!(c("pdf dans le dossier Clients"), (None, Some("Clients".into()), 0, None));
        assert_eq!(c("pdf in the \"Old stuff\" folder"), (None, Some("Old stuff".into()), 0, None));
        assert_eq!(c("pdf dans D:"), (path(r"D:\"), None, 0, None));
        assert_eq!(c(r"pdf dans \\server\share"), (None, None, 0, Some(Unfit::Network)));
        assert_eq!(c(r"dans D:\mes docs créé hier").0, path(r"D:\mes docs"), "up to a word that says something else");
        let r = read(r"dans D:\mes docs de mars edf", TODAY, true, &|p| [r"D:\mes", r"D:\mes docs de mars"].contains(&p));
        assert_eq!((r.criteria.folder, r.criteria.words), (path(r"D:\mes docs de mars"), vec![vec!["edf".to_string()]]));
    }
    #[test]
    fn what_is_not_understood_is_named() {
        for t in [
            "la facture que le plombier m'a envoyée avant l'hiver",
            "the contract I sent around Christmas",
            "les plus gros fichiers",
            "photos sans chat",
            "créé par Paul",
            "un long texte avec beaucoup trop de mots dedans ici",
        ] {
            assert!(!p(t).unsure.is_empty(), "{t}");
        }
    }
}
