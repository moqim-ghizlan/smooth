//! What an AI writes, as blocks that can be drawn. It writes Markdown, and here only the part of it is read that turns up in
//! answers. The text may end anywhere, as it does while it is being written. Nothing that is named in it is ever loaded.
use std::collections::HashSet;
use std::ops::Range;

/// Text with the places where it looks different. The places count units of UTF-16, as Windows does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub marks: Vec<(Range<u32>, Mark)>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Bold,
    Italic,
    Code,
    /// An address that begins with http. A picture is one too: loading it would tell somebody that, and what, was answered.
    Link(String),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(Rich),
    /// From 1, the biggest, to 3.
    Head(u8, Rich),
    /// `depth` is 0 or 1. The sign is empty where an item goes on after an empty line.
    Item {
        depth: u8,
        sign: String,
        text: Rich,
    },
    Quote(Rich),
    /// Also what has to stand in columns. Without a name of a language it is not known, or a table.
    Code {
        name: String,
        text: String,
    },
    Rule,
}

/// `coming`: there is more to come, so what is open at the end is taken for what it will be.
pub fn read(text: &str, coming: bool) -> Vec<Block> {
    let mut lines: Vec<&str> = text.lines().collect();
    // The first signs of a line do not tell yet what it will be.
    let undecided = |l: &str| !l.trim().is_empty() && l.trim().chars().all(|c| "`*#_-~|+>=".contains(c));
    if coming && !text.ends_with('\n') && lines.last().is_some_and(|l| undecided(l)) {
        lines.pop();
    }
    let mut r = Reader { out: vec![], open: None, indents: vec![] };
    let mut i = 0;
    while i < lines.len() {
        i += r.take(&lines[i..]);
    }
    r.close(coming);
    r.out
}

/// What the lines of a block are collected for.
enum Kind {
    Text,
    Item(u8, String),
    Quote,
}
struct Reader {
    out: Vec<Block>,
    open: Option<(Kind, String)>,
    /// How far the lists are moved in that are open.
    indents: Vec<usize>,
}
impl Reader {
    fn close(&mut self, coming: bool) {
        let Some((kind, text)) = self.open.take() else { return };
        let text = rich(text.trim_end(), coming);
        self.out.push(match kind {
            Kind::Text => Block::Text(text),
            Kind::Item(depth, sign) => Block::Item { depth, sign, text },
            Kind::Quote => Block::Quote(text),
        });
    }
    /// Reads the next block or line and says how many lines that were.
    fn take(&mut self, lines: &[&str]) -> usize {
        let line = lines[0];
        let t = line.trim();
        let indent = line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        if t.is_empty() {
            self.close(false);
            return 1;
        }
        if let Some((sign, name)) = fence(t) {
            self.close(false);
            let inside: Vec<&str> = lines[1..].iter().copied().take_while(|l| !closes(l, sign)).collect();
            let text: Vec<&str> = inside.iter().map(|l| without_indent(l, indent)).collect();
            self.out.push(Block::Code { name, text: text.join("\n") });
            return (inside.len() + 2).min(lines.len());
        }
        if let Some((level, rest)) = heading(t) {
            self.close(false);
            self.indents.clear();
            self.out.push(Block::Head(level, rich(rest, false)));
            return 1;
        }
        if is_rule(t) {
            self.close(false);
            self.indents.clear();
            self.out.push(Block::Rule);
            return 1;
        }
        if let Some((sign, rest)) = item(t) {
            self.close(false);
            // One that is further in than the one before is a list in that list.
            while self.indents.len() > 1 && self.indents.last().is_some_and(|i| indent < *i) {
                self.indents.pop();
            }
            match self.indents.last() {
                Some(i) if indent >= i + 2 => self.indents.push(indent),
                Some(_) => {}
                None => self.indents.push(indent),
            }
            self.open = Some((Kind::Item((self.indents.len() - 1).min(1) as u8, sign), rest));
            return 1;
        }
        if let Some(rest) = t.strip_prefix('>') {
            let rest = rest.trim_start_matches(['>', ' ']);
            match &mut self.open {
                Some((Kind::Quote, all)) => push_line(all, rest),
                _ => {
                    self.close(false);
                    self.open = Some((Kind::Quote, rest.into()));
                }
            }
            return 1;
        }
        if t.contains('|') && lines.get(1).is_some_and(|l| is_divider(l)) {
            self.close(false);
            let rows = lines.iter().take_while(|l| l.contains('|')).count().max(2);
            self.out.push(Block::Code { name: String::new(), text: table(&lines[..rows]) });
            return rows;
        }
        match &mut self.open {
            Some((_, all)) => push_line(all, t),
            // Further in below an item it belongs to it.
            None if indent >= 2 && !self.indents.is_empty() => self.open = Some((Kind::Item((self.indents.len() - 1).min(1) as u8, String::new()), t.into())),
            None => {
                self.indents.clear();
                self.open = Some((Kind::Text, t.into()));
            }
        }
        1
    }
}
fn push_line(all: &mut String, line: &str) {
    if !all.is_empty() {
        all.push('\n');
    }
    all.push_str(line);
}

/// Three or more signs begin a block of code: which, how many, and the name of the language behind them.
fn fence(t: &str) -> Option<((char, usize), String)> {
    let sign = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|c| *c == sign).count();
    let rest = &t[n..];
    // Code inside a line can have three of them as well.
    if n < 3 || sign == '`' && rest.contains('`') {
        return None;
    }
    let name = rest.trim().split([' ', '{', ',']).next().unwrap_or("");
    Some(((sign, n), name.chars().filter(|c| !c.is_control()).take(24).collect()))
}
fn closes(line: &str, (sign, n): (char, usize)) -> bool {
    let t = line.trim();
    t.chars().count() >= n && t.chars().all(|c| c == sign)
}
fn without_indent(line: &str, n: usize) -> &str {
    let spaces = line.bytes().take(n).take_while(|b| *b == b' ').count();
    &line[spaces..]
}
fn heading(t: &str) -> Option<(u8, &str)> {
    let n = t.bytes().take_while(|b| *b == b'#').count();
    let rest = t[n..].strip_prefix([' ', '\t'])?.trim().trim_end_matches('#').trim_end();
    ((1..=6).contains(&n) && !rest.is_empty()).then_some((n.min(3) as u8, rest))
}
fn is_rule(t: &str) -> bool {
    let first = t.chars().next().unwrap_or(' ');
    matches!(first, '-' | '*' | '_') && t.chars().all(|c| c == first || c == ' ') && t.chars().filter(|c| *c == first).count() >= 3
}
fn item(t: &str) -> Option<(String, String)> {
    let (sign, rest) = if let Some(rest) = t.strip_prefix(['-', '*', '+']) {
        ("•".to_string(), rest)
    } else {
        let n = t.bytes().take_while(u8::is_ascii_digit).count();
        let rest = t[n..].strip_prefix(['.', ')'])?;
        if !(1..=9).contains(&n) {
            return None;
        }
        (format!("{}.", &t[..n]), rest)
    };
    let rest = rest.strip_prefix([' ', '\t'])?.trim_start();
    let done = |p: &str, sign: &str| rest.strip_prefix(p).map(|r| format!("{sign} {}", r.trim_start()));
    let rest = done("[ ] ", "☐").or_else(|| done("[x] ", "☑")).or_else(|| done("[X] ", "☑")).unwrap_or_else(|| rest.into());
    Some((sign, rest))
}

/// The line between the names of the columns and the rest.
fn is_divider(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.contains('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}
/// Cells are parted by a stroke, except one behind a backslash.
fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let mut all = vec![String::new()];
    let mut signs = t.chars().peekable();
    while let Some(c) = signs.next() {
        match c {
            '\\' if signs.peek() == Some(&'|') => all.last_mut().into_iter().for_each(|s| s.push('|')),
            '|' if all.len() < 64 => all.push(String::new()),
            '|' if matches!(all.last(), Some(s) if s.ends_with('|')) => {}
            _ => all.last_mut().into_iter().for_each(|s| s.push(c)),
        }
    }
    if all.len() > 1 && all.last().is_some_and(|s| s.trim().is_empty()) {
        all.pop();
    }
    all.iter().map(|c| rich(c.trim(), false).text.replace('\n', " ")).collect()
}
/// How many columns of a typeface with equal widths a text takes. Chinese and its neighbours are twice as wide.
fn columns(s: &str) -> usize {
    s.chars()
        .map(|c| {
            if matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}' | '\u{1f300}'..='\u{1faff}') {
                2
            } else {
                1
            }
        })
        .sum()
}
fn table(lines: &[&str]) -> String {
    let rows: Vec<Vec<String>> = lines.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, l)| cells(l)).collect();
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    // One long cell must not push all others out of sight.
    const WIDEST: usize = 40;
    let widths: Vec<usize> = (0..n).map(|i| rows.iter().filter_map(|r| r.get(i)).map(|c| columns(c)).max().unwrap_or(0).min(WIDEST)).collect();
    let line = |r: &Vec<String>| {
        let cells = r.iter().zip(&widths).map(|(c, w)| format!("{c}{}", " ".repeat(w.saturating_sub(columns(c)))));
        cells.collect::<Vec<_>>().join("  ").trim_end().to_string()
    };
    let mut all: Vec<String> = rows.iter().map(line).collect();
    all.insert(1.min(all.len()), widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("  "));
    all.join("\n")
}

/// An address that may be opened by a click, if it is one: of the web, and without a name before the host, which makes
/// `https://bank.com@example.org` look like a bank.
pub fn address(s: &str) -> Option<String> {
    let s = s.trim();
    let head = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    let rest = if head == "https://" { &s[8..] } else { s.get(7..).filter(|_| head.starts_with("http://"))? };
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let hidden = |c: char| c.is_control() || c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '"' | '<' | '>' | '\\');
    (!host.is_empty() && !host.contains('@') && s.len() <= 2000 && !s.contains(hidden)).then(|| s.into())
}

/// Writes text and keeps count of it.
#[derive(Default)]
struct Pen {
    out: Rich,
    at: u32,
}
impl Pen {
    fn push(&mut self, c: char) {
        self.out.text.push(c);
        self.at += c.len_utf16() as u32;
    }
    fn write(&mut self, s: &[char]) {
        s.iter().for_each(|c| self.push(*c));
    }
    fn mark(&mut self, from: u32, m: Mark) {
        if from < self.at {
            self.out.marks.push((from..self.at, m));
        }
    }
}
/// Stars or strokes that wait for their like.
struct Waiting {
    sign: char,
    n: usize,
    /// Where they stand in the text that was written, which has them in it until the others are found.
    at: u32,
    byte: usize,
}

/// The marks inside a paragraph. What has no end is shown as it is, unless it may still come.
pub fn rich(text: &str, coming: bool) -> Rich {
    let c: Vec<char> = text.chars().collect();
    spans(&c, coming, true)
}
fn spans(c: &[char], coming: bool, links: bool) -> Rich {
    let mut pen = Pen::default();
    let mut waiting: Vec<Waiting> = vec![];
    // So many of ` have no end any more: that is not looked for again and again.
    let mut endless: HashSet<usize> = HashSet::new();
    let mut i = 0;
    while i < c.len() {
        let run = |at: usize| c[at..].iter().take_while(|x| **x == c[at]).count();
        match c[i] {
            '\\' if c.get(i + 1).is_some_and(char::is_ascii_punctuation) => {
                pen.push(c[i + 1]);
                i += 2;
            }
            '`' => {
                let n = run(i);
                let end = if endless.contains(&n) { None } else { code_end(c, i + n, n) };
                let to = end.or((coming && i + n < c.len()).then_some(c.len()));
                match to {
                    Some(to) => {
                        let from = pen.at;
                        let inside = &c[i + n..to];
                        // A space on both sides is only there to keep the signs apart.
                        let spaced = inside.len() > 2 && inside[0] == ' ' && inside[inside.len() - 1] == ' ';
                        pen.write(if spaced { &inside[1..inside.len() - 1] } else { inside });
                        pen.mark(from, Mark::Code);
                        i = (to + n).min(c.len());
                    }
                    None => {
                        endless.insert(n);
                        pen.write(&c[i..i + n]);
                        i += n;
                    }
                }
            }
            s @ ('*' | '_') => {
                let n = run(i);
                let before = i.checked_sub(1).map(|b| c[b]);
                let after = c.get(i + n).copied();
                let word = |x: Option<char>| x.is_some_and(char::is_alphanumeric);
                let space = |x: Option<char>| x.is_none_or(char::is_whitespace);
                // Inside a word a stroke is part of a name: some_file_name.
                let (opens, ends) = (!space(after) && !(s == '_' && word(before)), !space(before) && !(s == '_' && word(after)));
                i += n;
                if n > 3 {
                    pen.write(&c[i - n..i]);
                    continue;
                }
                let found = if ends { waiting.iter().rposition(|w| w.sign == s && (w.n == n || w.n == 3 || n == 3 && waiting.len() > 1)) } else { None };
                match found {
                    Some(k) => {
                        let mut left = n;
                        let mut k = k;
                        loop {
                            let w = waiting.remove(k);
                            // Whatever waited after it has no end.
                            waiting.truncate(k);
                            let used = w.n.min(left);
                            remove(&mut pen, &w, used);
                            let from = w.at + (w.n - used) as u32;
                            if used != 2 {
                                pen.mark(from, Mark::Italic);
                            }
                            if used >= 2 {
                                pen.mark(from, Mark::Bold);
                            }
                            left -= used;
                            if w.n > used {
                                waiting.push(Waiting { n: w.n - used, ..w });
                            }
                            match waiting.iter().rposition(|w| w.sign == s && w.n <= left) {
                                Some(next) if left > 0 => k = next,
                                _ => break,
                            }
                        }
                        (0..left).for_each(|_| pen.push(s));
                    }
                    None => {
                        // More than a few of them open are no marks but stars.
                        if opens && waiting.len() < 8 {
                            waiting.push(Waiting { sign: s, n, at: pen.at, byte: pen.out.text.len() });
                        }
                        pen.write(&c[i - n..i]);
                    }
                }
            }
            '[' | '!' if links && (c[i] == '[' || c.get(i + 1) == Some(&'[')) => {
                let from = i + usize::from(c[i] == '!');
                match link(c, from) {
                    Some((label, url, next)) => {
                        let at = pen.at;
                        let label = spans(label, false, false);
                        let empty = label.text.trim().is_empty();
                        pen.write(&if empty { url.chars().collect::<Vec<_>>() } else { label.text.chars().collect() });
                        if !empty {
                            pen.out.marks.extend(label.marks.into_iter().map(|(r, m)| (r.start + at..r.end + at, m)));
                        }
                        pen.mark(at, Mark::Link(url));
                        i = next;
                    }
                    None => {
                        pen.write(&c[i..=from]);
                        i = from + 1;
                    }
                }
            }
            'h' | 'H' | '<' if links && !i.checked_sub(1).is_some_and(|b| c[b].is_alphanumeric()) => match plain_link(c, i) {
                Some((url, next)) => {
                    let at = pen.at;
                    url.chars().for_each(|x| pen.push(x));
                    pen.mark(at, Mark::Link(url));
                    i = next;
                }
                None => {
                    pen.push(c[i]);
                    i += 1;
                }
            },
            x => {
                // What nobody sees can turn the text around it.
                if !matches!(x, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') && (!x.is_control() || x == '\n' || x == '\t') {
                    pen.push(x);
                }
                i += 1;
            }
        }
    }
    if coming {
        // It will be closed, most likely, and then looks as it does now.
        for w in std::mem::take(&mut waiting).into_iter().rev() {
            remove(&mut pen, &w, w.n);
            if w.n != 2 {
                pen.mark(w.at, Mark::Italic);
            }
            if w.n >= 2 {
                pen.mark(w.at, Mark::Bold);
            }
        }
    }
    pen.out.marks.sort_by_key(|(r, _)| (r.start, r.end));
    pen.out
}
/// Takes the signs out again that turned out to be marks. Everything after them moves.
fn remove(pen: &mut Pen, w: &Waiting, used: usize) {
    let (byte, at, n) = (w.byte + w.n - used, w.at + (w.n - used) as u32, used as u32);
    pen.out.text.replace_range(byte..byte + used, "");
    pen.at -= n;
    for (r, _) in pen.out.marks.iter_mut() {
        if r.start > at {
            r.start -= n;
        }
        if r.end > at {
            r.end -= n;
        }
    }
}
fn code_end(c: &[char], from: usize, n: usize) -> Option<usize> {
    let mut i = from;
    while i < c.len() {
        if c[i] != '`' {
            i += 1;
            continue;
        }
        let run = c[i..].iter().take_while(|x| **x == '`').count();
        if run == n {
            return Some(i);
        }
        i += run;
    }
    None
}
/// `[label](address)` from its first sign on, and where it ends.
fn link(c: &[char], from: usize) -> Option<(&[char], String, usize)> {
    let mut depth = 0;
    let near = &c[from..(from + 500).min(c.len())];
    let end = near.iter().position(|x| {
        depth += i32::from(*x == '[') - i32::from(*x == ']');
        depth == 0
    })?;
    let to = from + end;
    if c.get(to + 1) != Some(&'(') {
        return None;
    }
    let rest = &c[to + 2..(to + 2 + 2100).min(c.len())];
    let mut depth = 1;
    let end = rest.iter().position(|x| {
        depth += i32::from(*x == '(') - i32::from(*x == ')');
        depth == 0 || *x == '\n'
    })?;
    if rest[end] != ')' {
        return None;
    }
    // Behind the address there may be a title.
    let all: String = rest[..end].iter().collect();
    let url = address(all.split_whitespace().next()?.trim_matches(['<', '>']))?;
    Some((&c[from + 1..to], url, to + 2 + end + 1))
}
/// An address as it is, or in angle brackets.
fn plain_link(c: &[char], from: usize) -> Option<(String, usize)> {
    let framed = c[from] == '<';
    let at = from + usize::from(framed);
    let is = |s: &str| s.chars().enumerate().all(|(i, x)| c.get(at + i).is_some_and(|y| y.eq_ignore_ascii_case(&x)));
    if !is("http://") && !is("https://") {
        return None;
    }
    let mut n = c[at..].iter().take(2000).take_while(|x| !x.is_whitespace() && !"<>\"`*|".contains(**x)).count();
    if framed {
        let url = address(&c[at..at + n].iter().collect::<String>())?;
        return (c.get(at + n) == Some(&'>')).then_some((url, at + n + 1));
    }
    // What ends the sentence does not belong to it, nor does a bracket that was opened before.
    while n > 0 {
        let s = &c[at..at + n];
        let count = |x| s.iter().filter(|y| **y == x).count();
        match s[n - 1] {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '。' | '，' | '、' | '_' => n -= 1,
            ')' if count(')') > count('(') => n -= 1,
            ']' if count(']') > count('[') => n -= 1,
            _ => break,
        }
    }
    Some((address(&c[at..at + n].iter().collect::<String>())?, at + n))
}

/// Whether a text is read from right to left, by its first letter. `None` if it has none.
pub fn rtl(text: &str) -> Option<bool> {
    text.chars().find(|c| c.is_alphabetic()).map(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plain(s: &str) -> Rich {
        Rich { text: s.into(), marks: vec![] }
    }
    /// The marked pieces, as they are in the text.
    fn pieces(r: &Rich) -> Vec<(String, Mark)> {
        let units: Vec<u16> = r.text.encode_utf16().collect();
        r.marks.iter().map(|(at, m)| (String::from_utf16(&units[at.start as usize..at.end as usize]).unwrap(), m.clone())).collect()
    }
    fn spans(s: &str) -> (String, Vec<(String, Mark)>) {
        let r = rich(s, false);
        (r.text.clone(), pieces(&r))
    }
    fn link(s: &str) -> Mark {
        Mark::Link(s.into())
    }
    const SAMPLE: &str = "# Big\nOne **bold** and *light* `code`.\nNext line with [a link](https://a.org/b(c)).\n\n- first\n  goes on\n  - inner **x**\n- second\n\n1. one\n2) two\n\n> said\n> twice\n\n```rust\nfn main() {\n    a();\n}\n```\n\n| a | bb |\n|---|:--|\n| 1 | 2 |\n\n---\n### Small\nEnd https://b.org/x.";
    #[test]
    fn every_kind_of_block() {
        let all = read(SAMPLE, false);
        let names: Vec<String> = all
            .iter()
            .map(|b| match b {
                Block::Text(r) => format!("text {}", r.text),
                Block::Head(n, r) => format!("head{n} {}", r.text),
                Block::Item { depth, sign, text } => format!("{depth}{sign} {}", text.text),
                Block::Quote(r) => format!("quote {}", r.text),
                Block::Code { name, text } => format!("code {name} {text}"),
                Block::Rule => "rule".into(),
            })
            .collect();
        let expected = [
            "head1 Big",
            "text One bold and light code.\nNext line with a link.",
            "0• first\ngoes on",
            "1• inner x",
            "0• second",
            "01. one",
            "02. two",
            "quote said\ntwice",
            "code rust fn main() {\n    a();\n}",
            "code  a  bb\n─  ──\n1  2",
            "rule",
            "head3 Small",
            "text End https://b.org/x.",
        ];
        assert_eq!(names, expected);
    }
    #[test]
    fn marks_inside_a_line() {
        assert_eq!(spans("a **b** c"), ("a b c".into(), vec![("b".into(), Mark::Bold)]));
        assert_eq!(spans("ż😀 *b* `c`").1, [("b".into(), Mark::Italic), ("c".into(), Mark::Code)]);
        assert_eq!(spans("***both***"), ("both".into(), vec![("both".into(), Mark::Italic), ("both".into(), Mark::Bold)]));
        assert_eq!(spans("**a *b* c**"), ("a b c".into(), vec![("a b c".into(), Mark::Bold), ("b".into(), Mark::Italic)]));
        assert_eq!(spans("**a *b***").0, "a b");
        // Code is left alone.
        assert_eq!(spans("`**a**` ``b`c``"), ("**a** b`c".into(), vec![("**a**".into(), Mark::Code), ("b`c".into(), Mark::Code)]));
        for same in ["2 * 3 * 4", "some_file_name", "a ** b", "*open", "**open", "`open", "a\u{a0}* b", "<b>html</b>", "[x]", "[x](", "![x]", "5*"] {
            assert_eq!(spans(same), (same.into(), vec![]), "{same}");
        }
        assert_eq!(spans(r"\*a\* C:\dir").0, r"*a* C:\dir");
    }
    #[test]
    fn links_lead_to_the_web_only_and_pictures_are_links() {
        assert_eq!(spans("see [the **site**](https://a.org/x \"t\")!"), ("see the site!".into(), vec![("the site".into(), link("https://a.org/x")), ("site".into(), Mark::Bold)]));
        assert_eq!(spans("![chart](https://a.org/p.png?d=secret)"), ("chart".into(), vec![("chart".into(), link("https://a.org/p.png?d=secret"))]));
        assert_eq!(spans("![](https://a.org/p.png)").0, "https://a.org/p.png");
        assert_eq!(spans("(https://a.org/x_(y)). <HTTP://b.org>").1.into_iter().map(|p| p.0).collect::<Vec<_>>(), ["https://a.org/x_(y)", "HTTP://b.org"]);
        for bad in ["[x](javascript:alert(1))", "[x](file:///c:/a.exe)", "[x](ms-settings:)", "[x](https://bank.com@evil.org)", "[x](https://)", "[x](C:\\a.exe)", "https://a@b.org"] {
            assert!(spans(bad).1.is_empty(), "{bad}");
        }
        for bad in ["http:/a", "https://a.org/\u{202e}gpj", "https:\\\\a.org", "httpsé://a", "é"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }
    #[test]
    fn what_is_open_at_the_end_looks_like_what_it_will_be() {
        assert_eq!(read("a **bo", true), [Block::Text(Rich { text: "a bo".into(), marks: vec![(2..4, Mark::Bold)] })]);
        assert_eq!(read("a **bo", false), [Block::Text(plain("a **bo"))]);
        assert_eq!(read("```py\nx = 1", true), [Block::Code { name: "py".into(), text: "x = 1".into() }]);
        assert_eq!(read("```py", false), [Block::Code { name: "py".into(), text: String::new() }]);
        for nothing_yet in ["a\n\n``", "a\n\n#", "a\n\n-", "a\n\n**"] {
            assert_eq!(read(nothing_yet, true), [Block::Text(plain("a"))], "{nothing_yet}");
        }
        assert!(read("", true).is_empty() && read("\n \n", false).is_empty());
    }
    #[test]
    fn what_stands_there_already_stays_while_more_comes() {
        let whole = read(SAMPLE, false);
        for (i, _) in SAMPLE.char_indices() {
            let so_far = read(&SAMPLE[..i], true);
            let done = so_far.len().saturating_sub(1);
            assert_eq!(so_far[..done], whole[..done], "{:?}", &SAMPLE[..i]);
        }
    }
    #[test]
    fn code_in_a_list_loses_only_the_indent_of_the_list() {
        assert_eq!(read("1. a\n   ```\n   x\n     y\n   ```\n2. b", false)[1], Block::Code { name: String::new(), text: "x\n  y".into() });
    }
    #[test]
    fn deep_lists_and_many_stars_take_no_time() {
        let t = std::time::Instant::now();
        for s in ["*", "**a", "_a ", "`", "[", "![", "` `` ", "[a](", "> ", "|", "\\", "<http://", "*a**b***c"] {
            read(&s.repeat(10_000), false);
            read(&s.repeat(10_000), true);
        }
        let deep: String = (0..1000).map(|i| format!("{}- x\n", " ".repeat(2 * i))).collect();
        assert!(read(&deep, false).iter().all(|b| matches!(b, Block::Item { depth: 0..=1, .. })));
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    }
    #[test]
    fn arabic_is_known_by_its_first_letter() {
        assert_eq!([rtl("1. مرحبا code"), rtl("Hi مرحبا"), rtl("123 ()")], [Some(true), Some(false), None]);
    }
}
