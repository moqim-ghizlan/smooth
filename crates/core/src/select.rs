//! What somebody has selected in a conversation: from where to where, what belongs to a word, and what of it is copied. Only what
//! was offered as a piece can be selected. Places are counted in the text and never on the screen, so they stay as more comes, as
//! the conversation is scrolled and as it is laid out anew.
use crate::edit::joined;
use std::ops::Range;

/// What a piece of a message is, as far as copying it is concerned.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A paragraph or a heading.
    Text,
    /// Just as somebody wrote it. Every line is a paragraph.
    Written,
    Item {
        depth: u8,
        sign: String,
    },
    Quote,
    /// Also a table.
    Code,
}
/// A part of a message that can be selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its number in the message. It keeps it while more is written below.
    pub no: usize,
    pub kind: Kind,
    pub text: String,
    /// How long the text is, in units of UTF-16.
    len: u32,
}
impl Piece {
    pub fn new(no: usize, kind: Kind, text: String) -> Piece {
        let len = text.chars().map(|c| c.len_utf16() as u32).sum();
        Piece { no, kind, text, len }
    }
    pub fn start(&self, turn: usize) -> Place {
        Place { turn, piece: self.no, unit: 0 }
    }
    pub fn end(&self, turn: usize) -> Place {
        Place { turn, piece: self.no, unit: self.len }
    }
}
/// A place in a conversation, in the order in which it is read: the number of the message, of the piece in it, and the unit of
/// UTF-16 in its text, as Windows counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub turn: usize,
    pub piece: usize,
    pub unit: u32,
}
/// How much is taken at once: after one click, two, and three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grain {
    #[default]
    Sign,
    Word,
    Paragraph,
}
impl Grain {
    pub fn after(clicks: u8) -> Grain {
        match clicks {
            0 | 1 => Grain::Sign,
            2 => Grain::Word,
            _ => Grain::Paragraph,
        }
    }
}
/// The pieces that are there, each with the number of its message, in the order in which they are read.
pub type Pieces<'a> = [(usize, &'a Piece)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    /// The conversation it is in.
    pub chat: u64,
    grain: Grain,
    /// What was taken first. It stays selected whichever way the rest goes.
    first: (Place, Place),
    now: (Place, Place),
}
impl Selection {
    pub fn start(chat: u64, at: Place, grain: Grain, all: &Pieces) -> Selection {
        let first = around(at, grain, all);
        Selection { chat, grain, first, now: first }
    }
    pub fn grain(&self) -> Grain {
        self.grain
    }
    /// From where it was begun to there.
    pub fn to(&mut self, at: Place, all: &Pieces) {
        let (from, to) = around(at, self.grain, all);
        self.now = (self.first.0.min(from), self.first.1.max(to));
    }
    /// The whole conversation, if there is anything in it.
    pub fn all(chat: u64, all: &Pieces) -> Option<Selection> {
        let now = (all.first().map(|(t, p)| p.start(*t))?, all.last().map(|(t, p)| p.end(*t))?);
        Some(Selection { chat, grain: Grain::Sign, first: now, now })
    }
    /// What of a piece is selected. What is no longer there is not.
    pub fn of(&self, turn: usize, p: &Piece) -> Option<Range<u32>> {
        let (from, to) = (self.now.0.max(p.start(turn)), self.now.1.min(p.end(turn)));
        if from >= to {
            return None;
        }
        let r = whole(p, from.unit)..whole(p, to.unit);
        (!r.is_empty()).then_some(r)
    }
    pub fn is_empty(&self, all: &Pieces) -> bool {
        !all.iter().any(|(t, p)| self.of(*t, p).is_some())
    }
    /// Whether that place is in it.
    pub fn has(&self, at: Place) -> bool {
        self.now.0 <= at && at < self.now.1
    }
    /// The text as it is seen: a list with its signs, code to the letter, and a free line between two blocks.
    pub fn copied(&self, all: &Pieces) -> String {
        let taken: Vec<_> = all.iter().filter_map(|(t, p)| Some((*t, *p, self.of(*t, p)?))).collect();
        // Of a single piece somebody wants the words alone.
        let several = taken.len() > 1;
        let mut out = String::new();
        let mut before: Option<(usize, &Kind)> = None;
        for (t, p, r) in taken {
            if let Some((turn, kind)) = before {
                let list = turn == t && matches!((kind, &p.kind), (Kind::Item { .. }, Kind::Item { .. }));
                out.push_str(if list { "\n" } else { "\n\n" });
            }
            before = Some((t, &p.kind));
            let text = cut(&p.text, &r);
            match &p.kind {
                Kind::Item { depth, sign } if several => {
                    let edge = "  ".repeat(usize::from(*depth));
                    let under = " ".repeat(if sign.is_empty() { 2 } else { sign.chars().count() + 1 });
                    let first = if sign.is_empty() { under.clone() } else { format!("{sign} ") };
                    for (i, l) in text.split('\n').enumerate() {
                        if i > 0 {
                            out.push('\n');
                        }
                        out.push_str(&edge);
                        // One whose beginning was left out does not get its sign back.
                        out.push_str(if i == 0 && r.start == 0 { &first } else { &under });
                        out.push_str(l);
                    }
                }
                Kind::Quote if several => out.push_str(&marked(text)),
                _ => out.push_str(text),
            }
        }
        out
    }
}

/// A passage to ask about, as it is put into the field: marked as a quote, with a free line below to write on.
pub fn quoted(text: &str) -> String {
    let text = text.trim_matches(['\n', '\r']);
    if text.trim().is_empty() {
        return String::new();
    }
    marked(&text.replace("\r\n", "\n")) + "\n\n"
}
fn marked(text: &str) -> String {
    text.split('\n').map(|l| format!("> {l}").trim_end().to_string()).collect::<Vec<_>>().join("\n")
}

/// Near the upper or the lower edge of what can be seen, or beyond it, a conversation scrolls while somebody selects: so far with
/// every step, up if it is less than nothing. `y` is counted from the upper edge, and `h` is how much can be seen.
pub fn pace(y: f32, h: f32) -> f32 {
    /// So close to an edge it begins.
    const NEAR: f32 = 14.0;
    const MOST: f32 = 26.0;
    let near = NEAR.min(h / 4.0);
    let (up, down) = (near - y, y - (h - near));
    let speed = |by: f32| (1.0 + by * 0.16).min(MOST);
    match () {
        _ if up > 0.0 => -speed(up),
        _ if down > 0.0 => speed(down),
        _ => 0.0,
    }
}

/// The word or the paragraph at a place, or the place itself.
fn around(at: Place, grain: Grain, all: &Pieces) -> (Place, Place) {
    let Some((_, p)) = all.iter().find(|(t, p)| (*t, p.no) == (at.turn, at.piece)) else { return (at, at) };
    let r = match grain {
        Grain::Sign => {
            let unit = whole(p, at.unit);
            unit..unit
        }
        Grain::Word => word(&p.text, at.unit),
        Grain::Paragraph if matches!(p.kind, Kind::Code | Kind::Written) => line(&p.text, at.unit),
        Grain::Paragraph => 0..p.len,
    };
    (Place { unit: r.start, ..at }, Place { unit: r.end, ..at })
}
/// The last place up to `unit` that does not cut a sign in half.
fn whole(p: &Piece, unit: u32) -> u32 {
    if unit == 0 || unit >= p.len {
        return unit.min(p.len);
    }
    let c: Vec<char> = p.text.chars().collect();
    let (mut at, mut last) = (0, 0);
    for (i, x) in c.iter().enumerate() {
        if at > unit {
            break;
        }
        if !joined(&c, i) {
            last = at;
        }
        at += x.len_utf16() as u32;
    }
    last
}
fn cut<'a>(text: &'a str, r: &Range<u32>) -> &'a str {
    let byte = |unit: u32| {
        let mut at = 0;
        text.char_indices()
            .find(|(_, c)| {
                let here = at >= unit;
                at += c.len_utf16() as u32;
                here
            })
            .map_or(text.len(), |(i, _)| i)
    };
    &text[byte(r.start)..byte(r.end)]
}

/// What stands together when it is clicked twice.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Letter,
    /// Without spaces between the words, a change of the script says the most.
    Han,
    Hiragana,
    Katakana,
    Space,
    Break,
    /// Every one for itself.
    Other,
}
fn class(c: char) -> Class {
    match c {
        '\n' | '\r' => Class::Break,
        '\u{3040}'..='\u{309f}' => Class::Hiragana,
        '\u{30a0}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9f}' => Class::Katakana,
        '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3134f}' | '々' => Class::Han,
        '_' => Class::Letter,
        c if c.is_whitespace() => Class::Space,
        c if c.is_alphanumeric() => Class::Letter,
        _ => Class::Other,
    }
}
fn word(text: &str, unit: u32) -> Range<u32> {
    let c: Vec<char> = text.chars().collect();
    if c.is_empty() {
        return 0..0;
    }
    let (mut at, mut i) = (0, 0);
    while i + 1 < c.len() && at + c[i].len_utf16() as u32 <= unit {
        at += c[i].len_utf16() as u32;
        i += 1;
    }
    while joined(&c, i) {
        i -= 1;
    }
    let letter = |i: usize| c.get(i).is_some_and(|c| class(*c) == Class::Letter);
    // A mark within a word, as in "don't" and "l'eau". An accent belongs to its letter wherever that is.
    let before = |i: usize| (0..i).rev().find(|j| !joined(&c, *j));
    let class_of = |i: usize| match c[i] {
        '\'' | '\u{2019}' if before(i).is_some_and(letter) && letter(i + 1) => Class::Letter,
        x => class(x),
    };
    let here = class_of(i);
    let (mut from, mut to) = (i, i + 1);
    let grows = !matches!(here, Class::Other | Class::Break);
    while let Some(j) = before(from).filter(|j| grows && class_of(*j) == here) {
        from = j;
    }
    while to < c.len() && (joined(&c, to) || grows && class_of(to) == here) {
        to += 1;
    }
    let units = |n: usize| c[..n].iter().map(|c| c.len_utf16() as u32).sum();
    units(from)..units(to)
}
fn line(text: &str, unit: u32) -> Range<u32> {
    let mut from = 0;
    for l in text.split('\n') {
        let to = from + l.encode_utf16().count() as u32;
        if unit <= to {
            return from..to;
        }
        from = to + 1;
    }
    from.saturating_sub(1)..from.saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::{read, Block};

    fn pieces(blocks: &[Block]) -> Vec<Piece> {
        let of = |(no, b): (usize, &Block)| match b {
            Block::Text(t) | Block::Head(_, t) => Some(Piece::new(no, Kind::Text, t.text.clone())),
            Block::Item { depth, sign, text } => Some(Piece::new(no, Kind::Item { depth: *depth, sign: sign.clone() }, text.text.clone())),
            Block::Quote(t) => Some(Piece::new(no, Kind::Quote, t.text.clone())),
            Block::Code { text, .. } => Some(Piece::new(no, Kind::Code, text.clone())),
            Block::Rule => None,
        };
        blocks.iter().enumerate().filter_map(of).collect()
    }
    fn answer(text: &str) -> Vec<Piece> {
        pieces(&read(text, false))
    }
    fn of(turns: &[Vec<Piece>]) -> Vec<(usize, &Piece)> {
        turns.iter().enumerate().flat_map(|(t, v)| v.iter().map(move |p| (t, p))).collect()
    }
    fn at(turn: usize, piece: usize, unit: u32) -> Place {
        Place { turn, piece, unit }
    }
    fn taken(text: &str, unit: u32, grain: Grain) -> String {
        let all = [vec![Piece::new(0, Kind::Written, text.into())]];
        Selection::start(1, at(0, 0, unit), grain, &of(&all)).copied(&of(&all))
    }

    #[test]
    fn it_goes_over_several_messages_both_ways() {
        let turns = [vec![Piece::new(0, Kind::Written, "Which one?".into())], answer("The first.\n\nOr the *second* one.")];
        let all = of(&turns);
        let mut s = Selection::start(7, at(0, 0, 6), Grain::Sign, &all);
        assert!(s.is_empty(&all) && s.copied(&all).is_empty());
        s.to(at(1, 1, 13), &all);
        assert_eq!(s.copied(&all), "one?\n\nThe first.\n\nOr the second");
        assert_eq!(s.of(1, &turns[1][0]), Some(0..10));
        assert!(s.has(at(1, 0, 3)) && !s.has(at(0, 0, 5)) && !s.has(at(1, 1, 13)));
        let mut back = Selection::start(7, at(1, 1, 13), Grain::Sign, &all);
        back.to(at(0, 0, 6), &all);
        assert_eq!(back.copied(&all), s.copied(&all));
        // And over the place where it was begun to the other side.
        back.to(at(1, 1, 17), &all);
        assert_eq!(back.copied(&all), " one");
        assert_eq!(Selection::all(7, &all).unwrap().copied(&all), "Which one?\n\nThe first.\n\nOr the second one.");
        assert_eq!(Selection::all(7, &[]), None);
    }
    #[test]
    fn two_clicks_take_a_word() {
        let word = |text: &str, unit| taken(text, unit, Grain::Word);
        for (unit, is) in [(0, "L'été"), (2, "L'été"), (4, "L'été"), (5, " "), (6, "file_2"), (11, "file_2"), (12, "."), (13, "txt"), (16, "txt")] {
            assert_eq!(word("L'été file_2.txt", unit), is, "{unit}");
        }
        assert_eq!(word("'quoted' 'x", 1), "quoted");
        assert_eq!(word("a   b", 2), "   ");
        // Accents behind their letters, short vowels of Arabic, and the sign that keeps two Persian letters apart.
        assert_eq!(word("un e\u{301}te\u{301} la", 4), "e\u{301}te\u{301}");
        assert_eq!(word("قال كَتَبَ الولد", 6), "كَتَبَ");
        assert_eq!(word("او می\u{200c}رود", 7), "می\u{200c}رود");
        assert_eq!(word("שלום עולם", 6), "עולם");
        assert_eq!(word("日本語をカタカナで書く", 1), "日本語");
        assert_eq!(word("日本語をカタカナで書く", 5), "カタカナ");
        assert_eq!((word("", 0), word("ab\ncd", 2)), (String::new(), "\n".into()));
    }
    #[test]
    fn a_sign_of_several_parts_is_never_cut() {
        for sign in ["👨‍👩‍👧", "👍🏽", "❤️", "🇫🇷", "😀", "e\u{301}"] {
            let text = format!("a {sign}{sign} b");
            let n = sign.encode_utf16().count() as u32;
            let all = [vec![Piece::new(0, Kind::Text, text.clone())]];
            let all = of(&all);
            for unit in 2..2 + n {
                if sign != "e\u{301}" {
                    assert_eq!(taken(&text, unit, Grain::Word), sign);
                }
                let mut s = Selection::start(1, at(0, 0, 0), Grain::Sign, &all);
                s.to(at(0, 0, unit), &all);
                assert_eq!(s.copied(&all), "a ", "{sign} at {unit}");
            }
        }
    }
    #[test]
    fn words_and_paragraphs_are_added_whole_and_the_first_one_stays() {
        let turns = [answer("one two three\n\nfour five\n\n```\nsix\nseven\n```")];
        let all = of(&turns);
        let mut s = Selection::start(1, at(0, 0, 5), Grain::Word, &all);
        assert_eq!(s.copied(&all), "two");
        s.to(at(0, 0, 9), &all);
        assert_eq!(s.copied(&all), "two three");
        s.to(at(0, 0, 1), &all);
        assert_eq!(s.copied(&all), "one two");
        let mut s = Selection::start(1, at(0, 1, 3), Grain::after(3), &all);
        assert_eq!(s.copied(&all), "four five");
        s.to(at(0, 2, 5), &all);
        assert_eq!(s.copied(&all), "four five\n\nsix\nseven");
        s.to(at(0, 0, 5), &all);
        assert_eq!(s.copied(&all), "one two three\n\nfour five");
        // In code a line is what a paragraph is elsewhere.
        assert_eq!(Selection::start(1, at(0, 2, 2), Grain::Paragraph, &all).copied(&all), "six");
        assert_eq!(taken("a\n\nbc", 2, Grain::Paragraph), "");
        assert_eq!(taken("a\n\nbc", 4, Grain::Paragraph), "bc");
    }
    #[test]
    fn what_is_copied_keeps_its_lines_lists_and_code() {
        let text = "# Title\n\nSome **bold** text\n\n- one\n  - in `it`\n- two\n\n3. three\n\n> said\n> twice\n\n```py\nif x:\n    y  = 1\n\n```\n\n| a | bb |\n|---|---|\n| 1 | 2 |\n\n---\nend";
        let turns = [answer(text)];
        let all = of(&turns);
        let is = Selection::all(1, &all).unwrap().copied(&all);
        let table = turns[0].iter().rfind(|p| p.kind == Kind::Code).unwrap().text.clone();
        assert!(table.contains("bb") && table.lines().count() >= 2);
        assert_eq!(is, format!("Title\n\nSome bold text\n\n• one\n  • in it\n• two\n3. three\n\n> said\n> twice\n\nif x:\n    y  = 1\n\n\n{table}\n\nend"));
        // Of one alone only the words, and no sign for one whose beginning was left out.
        let item = turns[0].iter().position(|p| matches!(p.kind, Kind::Item { .. })).unwrap();
        assert_eq!(Selection::start(1, at(0, turns[0][item].no, 1), Grain::Paragraph, &all).copied(&all), "one");
        let mut s = Selection::start(1, at(0, turns[0][item].no, 1), Grain::Sign, &all);
        s.to(at(0, turns[0][item + 2].no, 3), &all);
        assert_eq!(s.copied(&all), "  ne\n  • in it\n• two");
    }
    #[test]
    fn it_stays_while_the_answer_is_being_written() {
        let text = "Take **this** one, and\n\n- that\n- or the other\n\nthen `go` on with the rest 😀 of it";
        let full = [answer(text)];
        let mut s = Selection::start(1, at(0, 0, 5), Grain::Word, &of(&full));
        s.to(at(0, 1, 2), &of(&full));
        let is = s.copied(&of(&full));
        assert_eq!(is, "this one, and\n\n• that");
        let from = text.find("or the").unwrap();
        for end in (from..text.len()).filter(|i| text.is_char_boundary(*i)) {
            let some = [pieces(&read(&text[..end], true))];
            assert_eq!(s.copied(&of(&some)), is, "{}", &text[..end]);
        }
    }
    #[test]
    fn what_is_gone_is_not_selected() {
        let turns = [answer("first\n\nsecond 😀")];
        let s = Selection::all(1, &of(&turns)).unwrap();
        let less = [answer("fir")];
        assert_eq!(s.copied(&of(&less)), "fir");
        assert!(s.is_empty(&[]));
        let mut s = Selection::start(1, at(0, 9, 4), Grain::Word, &of(&turns));
        s.to(at(4, 0, 900), &of(&turns));
        assert!(s.is_empty(&of(&turns)));
        // A place in the middle of a sign that came instead of another one.
        let mut s = Selection::start(1, at(0, 0, 0), Grain::Sign, &of(&turns));
        s.to(at(0, 0, 2), &of(&turns));
        assert_eq!(s.copied(&of(&[answer("a😀b")])), "a");
    }
    #[test]
    fn a_passage_is_quoted_line_by_line() {
        assert_eq!(quoted("one\n\n  two\n"), "> one\n>\n>   two\n\n");
        assert_eq!(quoted("a\r\nb"), "> a\n> b\n\n");
        assert_eq!((quoted(""), quoted(" \n ")), (String::new(), String::new()));
    }
    #[test]
    fn it_scrolls_near_the_edges_and_faster_beyond_them() {
        let h = 400.0;
        assert_eq!((pace(200.0, h), pace(14.0, h), pace(386.0, h)), (0.0, 0.0, 0.0));
        assert!(pace(5.0, h) < 0.0 && pace(395.0, h) > 0.0);
        assert!(pace(-80.0, h) < pace(-5.0, h) && pace(480.0, h) > pace(405.0, h));
        assert_eq!(pace(1e5, h), -pace(-1e5, h));
        assert!(pace(1e5, h) <= 26.0);
        // There is a middle however low it is.
        assert_eq!(pace(10.0, 20.0), 0.0);
    }
}
