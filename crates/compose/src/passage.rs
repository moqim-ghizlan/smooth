//! Text over several lines in which pieces look different, and in which places can be found: what an AI has answered, and what
//! somebody writes to it.
use crate::painter::{Align, Painter, Shared};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::ops::Range;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Vector2;

/// How a piece of a text differs from the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Bold,
    Italic,
    /// All letters equally wide, as code is written.
    Code,
    /// In another colour, with a line below.
    Link,
}

/// Laid out once, and then as often drawn as needed: it does not belong to a device. Ranges count units of UTF-16, and places
/// are counted from its upper left corner.
pub struct Passage {
    layout: IDWriteTextLayout,
    links: Vec<Range<u32>>,
    units: u32,
    width: f32,
    pub height: f32,
    /// How much of the width it really needs.
    pub used: f32,
}

fn range(r: &Range<u32>) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE { startPosition: r.start, length: r.end.saturating_sub(r.start) }
}

impl Shared {
    /// `rtl`: how it is read. It begins at that side of the width. `code`: all of it is code.
    #[allow(clippy::too_many_arguments)]
    pub fn passage(&self, text: &str, size: f32, weight: u16, width: f32, rtl: bool, code: bool, looks: &[(Range<u32>, Look)]) -> Result<Passage> {
        let utf: Vec<u16> = text.encode_utf16().collect();
        let units = utf.len() as u32;
        let width = width.max(1.0);
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: units };
        unsafe {
            let f = self.format(size, weight, Align::Left, true, false, rtl)?;
            let l = self.dwrite.CreateTextLayout(&utf, &f, width, 1e6)?;
            // Nothing of it is ever cut off: what has no spaces is broken where the line ends.
            l.SetTrimming(&DWRITE_TRIMMING::default(), None)?;
            let fixed = || if self.has_family("Cascadia Mono") { h!("Cascadia Mono") } else { h!("Consolas") };
            if code {
                l.SetFontFamilyName(fixed(), all)?;
            }
            let mut links = vec![];
            for (r, look) in looks.iter().filter(|(r, _)| r.start < r.end && r.end <= units) {
                match look {
                    Look::Bold => l.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range(r))?,
                    Look::Italic => l.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range(r))?,
                    Look::Code => {
                        l.SetFontFamilyName(fixed(), range(r))?;
                        l.SetFontSize(size * 0.93, range(r))?;
                    }
                    Look::Link => {
                        l.SetUnderline(true, range(r))?;
                        links.push(r.clone());
                    }
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok(Passage { layout: l, links, units, width, height: m.height, used: m.width })
        }
    }
}

impl Passage {
    /// Where a piece of the text is, line by line.
    pub fn boxes(&self, r: Range<u32>) -> Vec<Rect> {
        let r = r.start.min(self.units)..r.end.min(self.units);
        if r.start >= r.end {
            return vec![];
        }
        // Never more pieces than characters, and mostly only a few.
        let mut found = vec![DWRITE_HIT_TEST_METRICS::default(); 16];
        let mut n = 0;
        let ask = |found: &mut Vec<_>, n: &mut u32| unsafe { self.layout.HitTestTextRange(r.start, r.end - r.start, 0.0, 0.0, Some(found), n) };
        if ask(&mut found, &mut n).is_err() {
            if n as usize <= found.len() {
                return vec![];
            }
            found.resize(n as usize, Default::default());
            if ask(&mut found, &mut n).is_err() {
                return vec![];
            }
        }
        found.iter().take(n as usize).map(|m| rect(m.left, m.top, m.width, m.height)).collect()
    }
    /// Where the caret stands in front of a unit: its left edge, its top and the height of the line.
    pub fn caret(&self, at: u32) -> (f32, f32, f32) {
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        match unsafe { self.layout.HitTestTextPosition(at.min(self.units), false, &mut x, &mut y, &mut m) } {
            Ok(()) => (x, y, m.height),
            Err(_) => (0.0, 0.0, 0.0),
        }
    }
    /// In front of which unit somebody points.
    pub fn at(&self, x: f32, y: f32) -> u32 {
        let (at, behind) = self.hit(x, y);
        at + behind
    }
    /// At which unit somebody points, on whichever half of it.
    pub fn over(&self, x: f32, y: f32) -> u32 {
        self.hit(x, y).0
    }
    /// The unit at a point, and how many there are to its end if that is nearer.
    fn hit(&self, x: f32, y: f32) -> (u32, u32) {
        let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        match unsafe { self.layout.HitTestPoint(x, y, &mut trail, &mut inside, &mut m) } {
            Ok(()) => (m.textPosition, if trail.as_bool() { m.length } else { 0 }),
            Err(_) => (0, 0),
        }
    }
    /// The unit every line begins with.
    pub fn lines(&self) -> Vec<u32> {
        let mut n = 0;
        let mut all = vec![DWRITE_LINE_METRICS::default(); 8];
        unsafe {
            if self.layout.GetLineMetrics(Some(&mut all), &mut n).is_err() {
                all.resize(n as usize, Default::default());
                if self.layout.GetLineMetrics(Some(&mut all), &mut n).is_err() {
                    return vec![0];
                }
            }
        }
        let mut at = 0;
        let mut starts = vec![];
        for l in all.iter().take(n as usize) {
            starts.push(at);
            at += l.length;
        }
        if starts.is_empty() {
            starts.push(0);
        }
        starts
    }
}

impl Painter<'_> {
    /// From the upper left corner of `a`, which is as wide as it was laid out.
    pub fn passage(&self, p: &Passage, a: Rect, col: Color, link: Color) {
        let a = rect(a.x, a.y, p.width, p.height);
        if !self.sees(a) {
            return;
        }
        let (Some(b), Some(other)) = (self.brush(col), self.brush(link)) else { return };
        let to = self.at(a);
        unsafe {
            for l in &p.links {
                let _ = p.layout.SetDrawingEffect(&other, range(l));
            }
            self.dc.DrawTextLayout(Vector2 { X: to.x, Y: to.y }, &p.layout, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            for l in &p.links {
                let _ = p.layout.SetDrawingEffect(None, range(l));
            }
        }
    }
    /// The places of `boxes` while the passage is drawn at `a`, the way whoever draws counts.
    pub fn places(&self, p: &Passage, a: Rect, r: Range<u32>) -> Vec<Rect> {
        let turn = |b: Rect| if self.mirrored() { rect(p.width - b.x - b.w, b.y, b.w, b.h) } else { b };
        p.boxes(r).into_iter().map(|b| turn(b).offset(a.x, a.y)).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::gfx::Gfx;
    use crate::Look;
    use windows::core::Result;
    #[test]
    fn every_place_in_a_text_over_several_lines_is_found() -> Result<()> {
        let fonts = Gfx::fonts()?;
        let text = "One two three four five six\n\nlast 😀 line\n";
        let p = fonts.passage(text, 14.0, 400, 90.0, false, false, &[])?;
        let lines = p.lines();
        // Four by its line breaks, and the first of them is too long for the width.
        assert!(lines.len() > 4 && lines[0] == 0 && lines.windows(2).all(|w| w[0] < w[1]), "{lines:?}");
        assert_eq!(*lines.last().unwrap(), text.encode_utf16().count() as u32, "behind a line break there is an empty line");
        let (mut before, high) = (0.0, p.caret(0).2);
        for l in &lines {
            let (x, y, h) = p.caret(*l);
            assert!(x < 1.0 && y >= before && h > 0.0, "{l}: {x} {y}");
            assert_eq!(p.at(0.0, y + h / 2.0), *l);
            before = y;
        }
        assert!(p.height >= high * lines.len() as f32 * 0.9);
        assert_eq!(p.boxes(0..27).len(), p.lines().iter().filter(|l| **l < 27).count());
        assert!(p.boxes(5..5).is_empty() && p.boxes(900..950).is_empty());
        // The right half of a letter is before the next one, and still that letter.
        let b = p.boxes(1..2)[0];
        assert_eq!((p.at(b.right() - 1.0, b.cy()), p.over(b.right() - 1.0, b.cy())), (2, 1));
        Ok(())
    }
    #[test]
    fn code_is_as_wide_whatever_it_says() -> Result<()> {
        let fonts = Gfx::fonts()?;
        let wide = |s: &str, code| fonts.passage(s, 14.0, 400, 500.0, false, code, &[]).map(|p| p.used);
        assert!((wide("iiii", true)? - wide("MMMM", true)?).abs() < 0.1);
        assert!(wide("iiii", false)? < wide("MMMM", false)?);
        let some = fonts.passage("ab iiii", 14.0, 400, 500.0, false, false, &[(3..7, Look::Code), (0..2, Look::Bold), (5..90, Look::Link)])?;
        assert!(some.used > wide("ab iiii", false)?);
        Ok(())
    }
}
