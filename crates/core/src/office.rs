//! The words in a document of Word, Excel, PowerPoint or LibreOffice. Each is a zip with texts in it, so no program is needed for that,
//! and nothing in it is carried out or fetched.
use crate::paths::ending;
use miniz_oxide::inflate::decompress_slice_iter_to_slice;

/// So much is unpacked at most, all parts together. A few bytes can unpack into any size.
const MOST: usize = 16 << 20;
/// Parts that are read, such as slides.
const PARTS: usize = 500;

pub const ENDINGS: [&str; 11] = ["docx", "docm", "dotx", "xlsx", "xlsm", "pptx", "pptm", "ppsx", "odt", "ods", "odp"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    /// There was more than is read.
    pub cut: bool,
}

/// `None` if it is no such document, or has a password, or is damaged where it matters.
pub fn read(name: &str, file: &[u8]) -> Option<Text> {
    let zip = Zip::open(file)?;
    let mut left = MOST;
    let mut out = Text::default();
    let mut part = |name: &str, out: &mut Text| -> Option<String> {
        let (text, cut) = zip.get(name, &mut left)?;
        out.cut |= cut;
        Some(String::from_utf8_lossy(&text).into_owned())
    };
    match ending(name).as_str() {
        "docx" | "docm" | "dotx" => out.text = plain(&part("word/document.xml", &mut out)?),
        "odt" | "ods" | "odp" => out.text = plain(&part("content.xml", &mut out)?),
        "pptx" | "pptm" | "ppsx" => {
            let all = zip.numbered("ppt/slides/slide");
            out.cut |= all.len() > PARTS;
            for (n, slide) in all.iter().take(PARTS) {
                let text = part(slide, &mut out).map(|x| plain(&x))?;
                out.text += &format!("[{n}]\n{}\n\n", text.trim());
            }
        }
        "xlsx" | "xlsm" => {
            // Most words are in a list of their own, and the cells have numbers that lead there.
            let shared: Vec<String> = part("xl/sharedStrings.xml", &mut out).map(|x| elements(&x, "si").map(plain).collect()).unwrap_or_default();
            let all = zip.numbered("xl/worksheets/sheet");
            out.cut |= all.len() > PARTS;
            for (n, sheet) in all.iter().take(PARTS) {
                let x = part(sheet, &mut out)?;
                out.text += &format!("[{n}]\n");
                cells(&x, &shared, &mut out);
                out.text.push('\n');
            }
        }
        _ => return None,
    }
    Some(out).filter(|t| !t.text.trim().is_empty())
}

fn cells(sheet: &str, shared: &[String], out: &mut Text) {
    for row in elements(sheet, "row") {
        let (mut line, mut long) = (vec![], 0);
        for cell in elements(row, "c") {
            let kind = attribute(cell, "t");
            let value = elements(cell, "v").next().map(plain);
            line.push(match (kind, value) {
                (Some("s"), Some(v)) => v.trim().parse::<usize>().ok().and_then(|n| shared.get(n)).map(|s| s.trim().replace('\n', " ")).unwrap_or_default(),
                (Some("inlineStr"), _) => elements(cell, "is").next().map(plain).unwrap_or_default().trim().replace('\n', " "),
                (_, v) => v.unwrap_or_default().trim().into(),
            });
            long += line.last().map_or(0, String::len) + 1;
            // One text that thousands of cells point to is the same trick as a zip that unpacks without end.
            if out.text.len() + long > MOST {
                out.cut = true;
                return;
            }
        }
        if line.iter().any(|c| !c.is_empty()) {
            out.text += &line.join("\t");
            out.text.push('\n');
        }
    }
}

/// From the opening sign of each element with that name to where it ends.
fn elements<'a>(x: &'a str, name: &'static str) -> impl Iterator<Item = &'a str> {
    let mut at = 0;
    std::iter::from_fn(move || loop {
        let from = at + x[at..].find('<')?;
        at = from + 1;
        let Some(rest) = x[at..].strip_prefix(name).filter(|r| r.starts_with([' ', '>', '/', '\n', '\r', '\t'])) else { continue };
        let open = rest.find('>')?;
        let inside = at + name.len() + open + 1;
        if rest[..open].ends_with('/') {
            at = inside;
            return Some(&x[from..inside]);
        }
        let end = format!("</{name}>");
        let to = x[inside..].find(&end).map_or(x.len(), |n| inside + n);
        at = to;
        return Some(&x[from..to]);
    })
}
fn attribute<'a>(element: &'a str, name: &str) -> Option<&'a str> {
    let head = &element[..element.find('>')?];
    let from = head.find(&format!(" {name}=\""))? + name.len() + 3;
    head[from..].split('"').next()
}

/// What is left without the signs around it. Paragraphs, rows and breaks become lines.
fn plain(x: &str) -> String {
    let mut out = String::new();
    let mut rest = x;
    while let Some(at) = rest.find('<') {
        words(&rest[..at], &mut out);
        let Some(end) = rest[at..].find('>') else { return out };
        let tag = &rest[at + 1..at + end];
        let name = tag.split([' ', '/', '\n', '\r', '\t']).find(|n| !n.is_empty()).unwrap_or("");
        let closes = tag.starts_with('/');
        match name {
            "w:p" | "a:p" | "text:p" | "text:h" | "w:tr" | "table:table-row" if closes => out.push('\n'),
            "w:br" | "a:br" | "text:line-break" | "w:cr" => out.push('\n'),
            "w:tab" | "text:tab" if !closes => out.push('\t'),
            "text:s" => out.push(' '),
            "w:tc" | "table:table-cell" | "a:tc" if closes => {
                // A cell ends with the end of a paragraph, and stays on the line of its row.
                while out.ends_with('\n') {
                    out.pop();
                }
                out.push('\t');
            }
            // What was deleted while changes are written down, and the commands of fields.
            "w:delText" | "w:instrText" if !closes && !tag.ends_with('/') => {
                let close = format!("</{name}>");
                let Some(n) = rest.find(&close) else { return out };
                rest = &rest[n + close.len()..];
                continue;
            }
            _ => {}
        }
        rest = &rest[at + end + 1..];
    }
    words(rest, &mut out);
    out
}
fn words(x: &str, out: &mut String) {
    let mut rest = x;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let code = name.strip_prefix("#x").map_or_else(|| name.strip_prefix('#').and_then(|n| n.parse().ok()), |h| u32::from_str_radix(h, 16).ok());
        match name {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => out.extend(code.and_then(char::from_u32)),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
}

/// The parts of a zip, from the list at its end.
struct Zip<'a> {
    file: &'a [u8],
    parts: Vec<Part>,
}
struct Part {
    name: String,
    packed: bool,
    size: usize,
    full: usize,
    at: usize,
}
fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}
impl<'a> Zip<'a> {
    fn open(file: &'a [u8]) -> Option<Self> {
        // A remark of up to 64 KB can stand behind the end.
        let from = file.len().saturating_sub(22 + 0xffff);
        let end = from + file.get(from..)?.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let (count, mut at) = (u16_at(file, end + 10)?, u32_at(file, end + 16)?);
        let mut parts = vec![];
        for _ in 0..count {
            if u32_at(file, at)? != 0x0201_4b50 {
                break;
            }
            let (flags, how) = (u16_at(file, at + 8)?, u16_at(file, at + 10)?);
            let (size, full) = (u32_at(file, at + 20)?, u32_at(file, at + 24)?);
            let (name, extra, remark) = (u16_at(file, at + 28)?, u16_at(file, at + 30)?, u16_at(file, at + 32)?);
            let text = file.get(at + 46..at + 46 + name)?;
            // The first bit says that there is a password.
            if flags & 1 == 0 && (how == 0 || how == 8) {
                parts.push(Part { name: String::from_utf8_lossy(text).into_owned(), packed: how == 8, size, full, at: u32_at(file, at + 42)? });
            }
            at += 46 + name + extra + remark;
        }
        Some(Self { file, parts })
    }
    /// A part, and whether it goes on.
    fn get(&self, name: &str, left: &mut usize) -> Option<(Vec<u8>, bool)> {
        let p = self.parts.iter().find(|p| p.name.eq_ignore_ascii_case(name))?;
        let from = p.at + 30 + u16_at(self.file, p.at + 26)? + u16_at(self.file, p.at + 28)?;
        let bytes = self.file.get(from..from.checked_add(p.size)?)?;
        // What it says of its size may be wrong; it only says how much room is made.
        let room = p.full.min(*left);
        let mut out = vec![0; room];
        let mut more = p.full > room;
        let n = if p.packed {
            match decompress_slice_iter_to_slice(&mut out, std::iter::once(bytes), false, true) {
                Ok(n) => n,
                Err(miniz_oxide::inflate::TINFLStatus::HasMoreOutput) => {
                    more = true;
                    room
                }
                Err(_) => return None,
            }
        } else {
            let n = bytes.len().min(room);
            out[..n].copy_from_slice(&bytes[..n]);
            n
        };
        out.truncate(n);
        *left -= n;
        Some((out, more))
    }
    /// `slide1.xml`, `slide2.xml`, `slide10.xml`, in the order of their numbers.
    fn numbered(&self, start: &str) -> Vec<(u32, String)> {
        let number = |n: &str| n.strip_prefix(start)?.strip_suffix(".xml")?.parse().ok();
        let mut all: Vec<(u32, String)> = self.parts.iter().filter_map(|p| Some((number(&p.name)?, p.name.clone()))).collect();
        all.sort();
        all
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use miniz_oxide::deflate::compress_to_vec;

    /// A zip as an office writes it. `lie`: what it says of the unpacked size of its parts.
    pub(crate) fn zip(parts: &[(&str, &str)], packed: bool, lie: Option<u32>) -> Vec<u8> {
        let (mut out, mut list) = (vec![], vec![]);
        for (name, text) in parts {
            let data = if packed { compress_to_vec(text.as_bytes(), 6) } else { text.as_bytes().to_vec() };
            let at = out.len() as u32;
            let how = if packed { 8u16 } else { 0 };
            let sizes = [(data.len() as u32).to_le_bytes(), lie.unwrap_or(text.len() as u32).to_le_bytes()].concat();
            out.extend([&b"PK\x03\x04\x14\0\0\0"[..], &how.to_le_bytes(), &[0; 8], &sizes, &(name.len() as u16).to_le_bytes(), &[0, 0], name.as_bytes(), &data].concat());
            list.extend([&b"PK\x01\x02\x14\0\x14\0\0\0"[..], &how.to_le_bytes(), &[0; 8], &sizes, &(name.len() as u16).to_le_bytes(), &[0; 12], &at.to_le_bytes(), name.as_bytes()].concat());
        }
        let (at, n) = (out.len() as u32, (parts.len() as u16).to_le_bytes());
        let size = (list.len() as u32).to_le_bytes();
        out.extend(list);
        out.extend([&b"PK\x05\x06\0\0\0\0"[..], &n, &n, &size, &at.to_le_bytes(), &[0, 0]].concat());
        out
    }
    #[test]
    fn reads_a_letter() {
        let x = "<?xml version=\"1.0\"?><w:document><w:body><w:p w:x=\"1\"><w:r><w:t>Éa &amp; b</w:t></w:r><w:r><w:tab/><w:t xml:space=\"preserve\">&#233;</w:t></w:r></w:p><w:p><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:t>Two</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>";
        for packed in [true, false] {
            let t = read("Letter.DOCX", &zip(&[("[Content_Types].xml", "x"), ("word/document.xml", x)], packed, None)).unwrap();
            assert_eq!((t.text.as_str(), t.cut), ("Éa & b\té\nTwo\n1\t2\t\n", false));
        }
        assert!(read("a.docx", &zip(&[("word/other.xml", x)], true, None)).is_none());
        assert!(read("a.docx", b"no zip").is_none() && read("a.docx", b"").is_none());
    }
    #[test]
    fn slides_come_in_their_order_and_cells_find_their_words() {
        let slide = |t: &str| format!("<p:sld><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>");
        let (a, b, c) = (slide("one"), slide("two"), slide("ten"));
        let t = read("a.pptx", &zip(&[("ppt/slides/slide10.xml", &c), ("ppt/slides/slide2.xml", &b), ("ppt/slides/slide1.xml", &a), ("ppt/slides/_rels/slide1.xml.rels", "x")], true, None)).unwrap();
        assert_eq!(t.text, "[1]\none\n\n[2]\ntwo\n\n[10]\nten\n\n");
        let words = "<sst><si><t>Name</t></si><si><r><t>Ann</t></r><r><t>a</t></r></si></sst>";
        let sheet = "<worksheet><cols><col/></cols><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"/><c r=\"C1\"><f>A1*2</f><v>3.5</v></c></row><row><c t=\"s\"><v>1</v></c><c t=\"s\"><v>99</v></c><c t=\"inlineStr\"><is><t>x</t></is></c></row></sheetData></worksheet>";
        let t = read("a.xlsx", &zip(&[("xl/worksheets/sheet1.xml", sheet), ("xl/sharedStrings.xml", words)], true, None)).unwrap();
        assert_eq!(t.text, "[1]\nName\t\t3.5\nAnna\t\tx\n\n");
    }
    #[test]
    fn a_small_file_does_not_unpack_without_end() {
        let big = format!("<w:p><w:t>{}", "a".repeat(MOST + 1000));
        let t = read("a.docx", &zip(&[("word/document.xml", &big)], true, None)).unwrap();
        assert!(t.cut && t.text.len() <= MOST);
        // It says it is small, and is not.
        let t = read("a.docx", &zip(&[("word/document.xml", &big)], true, Some(100))).unwrap();
        assert!(t.cut && t.text.len() <= 100);
        // Or that it is huge.
        assert!(read("a.docx", &zip(&[("word/document.xml", "<w:t>a</w:t>")], true, Some(u32::MAX))).unwrap().text == "a");
    }
}
