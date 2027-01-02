//! Finds QR codes in a picture of a screen: straight or turned by a quarter, dark on light or the other way round, and also cut
//! tight, next to text or with a logo. Seen at an angle, as through a camera, they are not found.
use crate::{
    qr::Code,
    qr_read::{self, Unread},
};

/// How light each point is, row by row.
pub struct Gray<'a> {
    pub w: usize,
    pub h: usize,
    pub light: &'a [u8],
}
impl Gray<'_> {
    /// Around the picture it is light.
    fn at(&self, x: f32, y: f32) -> f32 {
        let inside = x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h;
        let light = inside.then(|| self.light.get(y as usize * self.w + x as usize)).flatten();
        light.map_or(255.0, |l| *l as f32)
    }
    /// The middle of a square, `m` wide, as one shade.
    fn square(&self, (x, y): (f32, f32), m: f32) -> f32 {
        const NEAR: [f32; 3] = [-0.2, 0.0, 0.2];
        NEAR.iter().flat_map(|dy| NEAR.iter().map(move |dx| self.at(x + dx * m, y + dy * m))).sum::<f32>() / 9.0
    }
    fn quarter(&self) -> (usize, usize, Vec<u8>) {
        let (w, h) = (self.w / 4, self.h / 4);
        let one = |x: usize, y: usize| (0..4).map(|k| self.light[(y * 4 + k) * self.w + x * 4..][..4].iter().map(|l| *l as u32).sum::<u32>()).sum::<u32>() / 16;
        (w, h, (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| one(x, y) as u8).collect())
    }
}

/// The codes in this picture, the largest first.
pub fn find(image: &Gray) -> Vec<Code> {
    looks(image).find(|c| !c.is_empty()).unwrap_or_default()
}
/// What the largest code says that can be read.
pub fn read(image: &Gray) -> Result<String, Unread> {
    let mut why = Unread::NoCode;
    for c in looks(image).flatten() {
        match qr_read::read(&c) {
            Ok(text) => return Ok(text),
            Err(e) => why = e,
        }
    }
    Err(why)
}
/// One look after the other, each only when it is asked for: with what is dark told from a wide surrounding, then from a narrow one for
/// a faint code next to something bright, and last from afar for a code that fills the screen.
fn looks<'a>(image: &'a Gray) -> impl Iterator<Item = Vec<Code>> + 'a {
    let whole = image.w.checked_mul(image.h) == Some(image.light.len());
    [(false, 4), (false, 1), (true, 4)].into_iter().filter(move |_| whole).map(|(afar, reach)| {
        if !afar {
            return look(image, reach);
        }
        let (w, h, light) = image.quarter();
        look(&Gray { w, h, light: &light }, reach)
    })
}
fn look(image: &Gray, reach: usize) -> Vec<Code> {
    if image.w < 21 || image.h < 21 {
        return vec![];
    }
    codes(image, &corners(image, &Cells::new(image, reach)))
}

const CELL: usize = 16;
/// Where the picture turns from dark to light, in squares of 16 points.
struct Cells {
    w: usize,
    /// The darkest and the lightest point, and what is halfway between those of the surrounding.
    all: Vec<(u8, u8, u8)>,
}
impl Cells {
    fn new(image: &Gray, reach: usize) -> Cells {
        let (w, h) = (image.w.div_ceil(CELL), image.h.div_ceil(CELL));
        let mut all = vec![(255, 0, 0); w * h];
        for (y, row) in image.light.chunks(image.w).enumerate() {
            for (cell, part) in all[y / CELL * w..].iter_mut().zip(row.chunks(CELL)) {
                *cell = part.iter().fold(*cell, |c, l| (c.0.min(*l), c.1.max(*l), 0));
            }
        }
        let half = |x: usize, y: usize| {
            let rows = y.saturating_sub(reach)..(y + reach + 1).min(h);
            let near = rows.flat_map(|r| &all[r * w + x.saturating_sub(reach)..r * w + (x + reach + 1).min(w)]);
            let (lo, hi) = near.fold((255, 0), |a, c| (c.0.min(a.0), c.1.max(a.1)));
            // Nothing to be seen here: as it is.
            if hi.saturating_sub(lo) < 16 {
                128
            } else {
                lo + (hi - lo).div_ceil(2)
            }
        };
        let halves: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| half(x, y)).collect();
        all.iter_mut().zip(halves).for_each(|(c, half)| c.2 = half);
        Cells { w, all }
    }
    /// Outside there is nothing.
    fn dark(&self, image: &Gray, x: i32, y: i32) -> Option<bool> {
        let (x, y) = (usize::try_from(x).ok().filter(|x| *x < image.w)?, usize::try_from(y).ok().filter(|y| *y < image.h)?);
        Some(*image.light.get(y * image.w + x)? < self.all.get(y / CELL * self.w + x / CELL)?.2)
    }
}

/// One of the three large marks.
#[derive(Clone, Copy, Debug)]
struct Corner {
    x: f32,
    y: f32,
    /// How wide one square of the code is.
    m: f32,
    /// How many of its squares are as they should be, of 33.
    fits: usize,
    /// Light on dark.
    turned: bool,
}
/// One, one, three, one and one, give or take half a square. Returns how wide one is.
fn is_mark(runs: [usize; 5]) -> Option<f32> {
    let all: usize = runs.iter().sum();
    let m = all as f32 / 7.0;
    let near = |run: usize, n: f32| (run as f32 - n * m).abs() <= n * m / 2.0;
    (all >= 12 && near(runs[0], 1.0) && near(runs[1], 1.0) && near(runs[2], 3.0) && near(runs[3], 1.0) && near(runs[4], 1.0)).then_some(m)
}
fn corners(image: &Gray, cells: &Cells) -> Vec<Corner> {
    const MOST: usize = 1000;
    let mut out: Vec<Corner> = vec![];
    // The middle of a mark is at least five rows high.
    for (y, row) in image.light.chunks(image.w).enumerate().step_by(2) {
        let (mut runs, mut dark, mut from) = ([0usize; 5], false, 0);
        let mut end = |x: usize, dark: bool, from: usize| {
            runs.rotate_left(1);
            runs[4] = x - from;
            let Some(m) = is_mark(runs) else { return };
            let middle = x as f32 - (runs[4] + runs[3]) as f32 - runs[2] as f32 / 2.0;
            let known = |c: &Corner| (c.x - middle).abs() < c.m && (c.y - y as f32).abs() < c.m * 2.0;
            if out.len() < MOST && !out.iter().any(known) {
                out.extend(corner(image, cells, (middle, y as f32 + 0.5), m, !dark));
            }
        };
        for (i, part) in row.chunks(CELL).enumerate() {
            let (lo, hi, half) = cells.all[y / CELL * cells.w + i];
            if if dark { hi < half } else { lo >= half } {
                continue;
            }
            for (k, l) in part.iter().enumerate() {
                if (*l < half) != dark {
                    let x = i * CELL + k;
                    end(x, dark, from);
                    (dark, from) = (!dark, x);
                }
            }
        }
        end(image.w, dark, from);
    }
    // A page of text has many that look a little like one.
    out.sort_by(|a, b| b.fits.cmp(&a.fits).then(b.m.total_cmp(&a.m)));
    out.truncate(30);
    out
}
/// Whether it is one also from top to bottom, and where exactly.
fn corner(image: &Gray, cells: &Cells, (mut x, mut y): (f32, f32), m: f32, turned: bool) -> Option<Corner> {
    let most = (m * 5.0) as i32;
    // From the middle both ways: how far its own shade goes, then the next, then the next.
    let across = |x: f32, y: f32, dx: i32, dy: i32| {
        let side = |s: i32| {
            let (mut runs, mut k) = ([0usize; 3], i32::from(s > 0));
            for (i, run) in runs.iter_mut().enumerate() {
                while k <= most && cells.dark(image, x as i32 + dx * s * k, y as i32 + dy * s * k) == Some((i != 1) != turned) {
                    (*run, k) = (*run + 1, k + 1);
                }
            }
            runs
        };
        let (a, b) = (side(-1), side(1));
        let m = is_mark([a[2], a[1], a[0] + b[0], b[1], b[2]])?;
        Some((m, (b[0] as f32 - a[0] as f32) / 2.0 + 1.0))
    };
    let (high, off) = across(x, y, 0, 1)?;
    y = y.floor() + off;
    let (wide, off) = across(x, y, 1, 0)?;
    x = x.floor() + off;
    let m = (high + wide) / 2.0;
    if high.max(wide) > high.min(wide) * 1.4 {
        return None;
    }
    // Where its weight is, to less than a point: a square is rarely a whole number of points wide.
    let edge = m * 2.0;
    let shade = [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)].iter().map(|(dx, dy)| image.at(x + dx * m, y + dy * m)).sum::<f32>() / 4.0;
    let (mut sum, mut sx, mut sy) = (0.0, 0.0, 0.0);
    // Huge ones are measured well enough with fewer points.
    let step = (m / 8.0).floor().max(1.0);
    let count = (edge / step) as i32;
    for (i, k) in (-count..=count).flat_map(|k| (-count..=count).map(move |i| (i, k))) {
        let (px, py) = ((x + i as f32 * step).floor() + 0.5, (y + k as f32 * step).floor() + 0.5);
        let weight = if turned { image.at(px, py) - shade } else { shade - image.at(px, py) }.max(0.0);
        (sum, sx, sy) = (sum + weight, sx + weight * (px - x), sy + weight * (py - y));
    }
    if sum > 0.0 {
        (x, y) = (x + sx / sum, y + sy / sum);
    }
    // Those that are the same in a round mark. Around one of these, the others may be anything.
    let sure = (-3..=3).flat_map(|dy: i32| (-3..=3).map(move |dx: i32| (dx, dy))).filter(|(dx, dy)| ![8, 13, 18].contains(&(dx * dx + dy * dy)));
    let squares: Vec<_> = sure.map(|(dx, dy)| (dx.abs().max(dy.abs()) != 2, image.square((x + dx as f32 * m, y + dy as f32 * m), m))).collect();
    let half = between(&squares, turned)?;
    let fits = squares.iter().filter(|(dark, light)| (*light < half) == (*dark != turned)).count();
    (fits >= 30).then_some(Corner { x, y, m, fits, turned })
}
/// The shade halfway between what should be dark and what should be light, if they differ.
fn between(all: &[(bool, f32)], turned: bool) -> Option<f32> {
    let mean = |dark: bool| {
        let of = all.iter().filter(|s| s.0 == dark).map(|s| s.1);
        of.clone().sum::<f32>() / of.count() as f32
    };
    let (dark, light) = (mean(true), mean(false));
    (if turned { dark - light } else { light - dark } >= 10.0).then_some((dark + light) / 2.0)
}

/// Three marks at a right angle with the dotted lines between them.
fn codes(image: &Gray, all: &[Corner]) -> Vec<Code> {
    let mut out: Vec<(f32, Code)> = vec![];
    for (i, a) in all.iter().enumerate() {
        let like = all.iter().enumerate().filter(|(k, b)| *k != i && b.turned == a.turned && b.m.max(a.m) < b.m.min(a.m) * 1.3);
        let ways: Vec<(f32, f32)> = like.map(|(_, b)| (b.x - a.x, b.y - a.y)).collect();
        let straight = |far: f32, off: f32| off.abs() <= a.m.max(far.abs() / 12.0) && far.abs() > a.m * 12.0;
        for across in ways.iter().filter(|w| straight(w.0, w.1)) {
            for down in ways.iter().filter(|w| straight(w.1, w.0)) {
                let (long, high) = (across.0.hypot(across.1), down.0.hypot(down.1));
                if (long - high).abs() > a.m + long * 0.02 {
                    continue;
                }
                // Which of the two is to the right once the code is upright.
                let (right, below) = if across.0 * down.1 > across.1 * down.0 { (across, down) } else { (down, across) };
                out.extend(code(image, a, *right, *below).map(|c| (long + a.m * 7.0, c)));
            }
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|c| c.1).collect()
}
fn code(image: &Gray, a: &Corner, right: (f32, f32), below: (f32, f32)) -> Option<Code> {
    let long = (right.0.hypot(right.1) + below.0.hypot(below.1)) / 2.0;
    let about = long / a.m + 7.0;
    // Over a large code a small error in the width of a square adds up. Its dotted lines say how many there are.
    let sizes = (1..=40).map(|v| v * 4 + 17).filter(|n| (*n as f32 - about).abs() <= (about * 0.08).max(3.0));
    let best = sizes.filter_map(|n| {
        let far = (n - 7) as f32;
        let m = long / far;
        let at = move |x: usize, y: usize| {
            let (i, k) = ((x as f32 - 3.0) / far, (y as f32 - 3.0) / far);
            image.square((a.x + right.0 * i + below.0 * k, a.y + right.1 * i + below.1 * k), m)
        };
        let dots: Vec<(bool, f32)> = (8..n - 8).flat_map(|i| [(i % 2 == 0, at(i, 6)), (i % 2 == 0, at(6, i))]).collect();
        let half = between(&dots, a.turned)?;
        let fits = dots.iter().filter(|(dark, light)| (*light < half) == (*dark != a.turned)).count() as f32 / dots.len() as f32;
        Some((fits, n, half, at))
    });
    let (_, n, half, at) = best.max_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 >= 0.85)?;
    Code::new(n, (0..n * n).map(|i| (at(i % n, i / n) < half) != a.turned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qr_read::tests::{sample, Dice};

    struct Picture {
        w: usize,
        h: usize,
        light: Vec<u8>,
    }
    impl Picture {
        fn new(w: usize, h: usize, light: u8) -> Picture {
            Picture { w, h, light: vec![light; w * h] }
        }
        fn gray(&self) -> Gray<'_> {
            Gray { w: self.w, h: self.h, light: &self.light }
        }
        fn fill(&mut self, (x0, y0): (usize, usize), (w, h): (usize, usize), light: u8) {
            (y0..y0 + h).for_each(|y| self.light[y * self.w + x0..][..w].fill(light));
        }
        /// As a browser draws it: a point on the edge of a square is a mix of both sides, or with `hard` what is in its middle.
        fn draw(&mut self, c: &Code, (x0, y0): (usize, usize), m: f32, (dark, light): (u8, u8), hard: bool) {
            let wide = (c.size as f32 * m) as usize;
            let steps: &[f32] = if hard { &[0.5] } else { &[0.125, 0.375, 0.625, 0.875] };
            let at = |p: usize, s: f32| (((p as f32 + s) / m) as usize).min(c.size - 1);
            for (x, y) in (0..wide).flat_map(|y| (0..wide).map(move |x| (x, y))) {
                let on = steps.iter().flat_map(|a| steps.iter().map(move |b| (a, b))).filter(|(a, b)| c.dark(at(x, **a), at(y, **b))).count();
                let part = on as f32 / (steps.len() * steps.len()) as f32;
                self.light[(y0 + y) * self.w + x0 + x] = (dark as f32 * part + light as f32 * (1.0 - part)).round() as u8;
            }
        }
        fn turned(&self) -> Picture {
            let light = (0..self.w * self.h).map(|i| self.light[(self.h - 1 - i % self.h) * self.w + i / self.h]).collect();
            Picture { w: self.h, h: self.w, light }
        }
        /// Each point as the middle of those around it.
        fn soft(&self) -> Picture {
            let at = |x: usize, y: usize| self.light[y.min(self.h - 1) * self.w + x.min(self.w - 1)] as u32;
            let one = |x: usize, y: usize| (0..9).map(|i| at((x + i % 3).saturating_sub(1), (y + i / 3).saturating_sub(1))).sum::<u32>() / 9;
            Picture { light: (0..self.w * self.h).map(|i| one(i % self.w, i / self.w) as u8).collect(), ..*self }
        }
    }
    const INK: (u8, u8) = (0, 255);
    fn page(c: &Code, m: f32, shades: (u8, u8), hard: bool) -> Picture {
        let wide = (c.size as f32 * m) as usize;
        let mut p = Picture::new(wide + 130, wide + 90, shades.1);
        p.draw(c, (71, 37), m, shades, hard);
        p
    }

    #[test]
    fn whatever_the_size_of_its_squares() {
        for head in ["1 L", "2 H", "7 Q", "14 Q", "27 Q", "40 L"] {
            let (c, text) = sample(head);
            for m in [2.0, 2.5, 3.0, 3.75, 4.0, 7.5, 20.0] {
                for hard in [false, true] {
                    if c.size < 30 || m < 4.0 || (c.size < 100 && m < 8.0) {
                        let p = page(&c, m, INK, hard);
                        assert_eq!(find(&p.gray()).first(), Some(&c), "{head}, {m} points, {hard}");
                        assert_eq!(read(&p.gray()).as_ref(), Ok(&text));
                    }
                }
            }
        }
    }
    #[test]
    fn a_code_that_fills_the_screen() {
        let (c, _) = sample("2 M");
        for m in [45.0, 60.0] {
            assert_eq!(find(&page(&c, m, INK, false).gray()), std::slice::from_ref(&c), "{m}");
        }
    }
    #[test]
    fn turned_by_quarters() {
        for head in ["1 M", "7 L", "10 M"] {
            let (c, _) = sample(head);
            let mut p = page(&c, 3.75, INK, false);
            for turn in 0..4 {
                assert_eq!(find(&p.gray()), std::slice::from_ref(&c), "{head}, {turn}");
                p = p.turned();
            }
        }
    }
    #[test]
    fn light_on_dark_and_grey_on_grey() {
        let (c, _) = sample("6 M");
        for shades in [(255, 0), (230, 30), (90, 130), (130, 90), (0, 60), (200, 255), (60, 20)] {
            for m in [2.0, 3.75, 7.5] {
                let p = page(&c, m, shades, false);
                assert_eq!(find(&p.gray()), std::slice::from_ref(&c), "{shades:?}, {m}");
            }
        }
    }
    #[test]
    fn a_grey_code_next_to_white() {
        let (c, _) = sample("6 M");
        let mut p = Picture::new(600, 400, 255);
        p.fill((100, 50), (300, 300), 110);
        p.draw(&c, (150, 90), 4.0, (60, 110), false);
        assert_eq!(find(&p.gray()), [c]);
    }
    #[test]
    fn soft_edges() {
        for head in ["2 Q", "10 M"] {
            let (c, _) = sample(head);
            for m in [3.0, 3.75, 6.0] {
                assert_eq!(find(&page(&c, m, INK, false).soft().gray()), std::slice::from_ref(&c), "{head}, {m}");
            }
        }
    }
    #[test]
    fn cut_tight() {
        for (head, m) in [("1 L", 4.0), ("6 M", 3.75), ("20 H", 2.0)] {
            let (c, _) = sample(head);
            let wide = (c.size as f32 * m) as usize;
            let mut p = Picture::new(wide, wide, 255);
            p.draw(&c, (0, 0), m, INK, false);
            assert_eq!(find(&p.gray()).first(), Some(&c), "{head}");
        }
    }
    #[test]
    fn with_a_logo_in_the_middle() {
        for (head, m) in [("2 H", 6.0), ("6 H", 4.0), ("9 H", 3.75)] {
            let (c, text) = sample(head);
            let mut p = page(&c, m, INK, false);
            let (wide, logo) = (c.size as f32 * m, (c.size as f32 * m * 0.22) as usize);
            p.fill((71 + wide as usize / 2 - logo / 2, 37 + wide as usize / 2 - logo / 2), (logo, logo), 140);
            assert_eq!(read(&p.gray()), Ok(text), "{head}");
        }
    }
    #[test]
    fn with_round_squares_and_corners() {
        let (c, text) = sample("6 Q");
        for m in [6.0f32, 10.0] {
            let wide = (c.size as f32 * m) as usize;
            let mut p = Picture::new(wide + 80, wide + 80, 255);
            let n = c.size as f32;
            for (x, y) in (0..wide).flat_map(|y| (0..wide).map(move |x| (x, y))) {
                let (u, v) = ((x as f32 + 0.5) / m, (y as f32 + 0.5) / m);
                let corner = [(3.5, 3.5), (n - 3.5, 3.5), (3.5, n - 3.5)].into_iter().find(|(a, b)| (u - a).abs() < 3.5 && (v - b).abs() < 3.5);
                let dark = match corner {
                    Some((a, b)) => {
                        let far = (u - a).hypot(v - b);
                        far < 1.5 || (2.5..3.5).contains(&far)
                    }
                    None => c.dark(u as usize, v as usize) && (u.fract() - 0.5).hypot(v.fract() - 0.5) < 0.45,
                };
                if dark {
                    p.light[(y + 40) * p.w + x + 40] = 20;
                }
            }
            assert_eq!(read(&p.gray()), Ok(text.clone()), "{m}");
        }
    }
    #[test]
    fn the_largest_of_several_comes_first() {
        let ((a, _), (b, _)) = (sample("6 M"), sample("2 M"));
        let mut p = Picture::new(700, 400, 255);
        p.draw(&b, (20, 20), 3.0, INK, false);
        p.draw(&a, (200, 40), 5.0, INK, false);
        p.draw(&b, (460, 40), 7.0, INK, false);
        assert_eq!(find(&p.gray()), [a, b.clone(), b]);
    }
    #[test]
    fn among_things_that_look_like_text() {
        let (c, text) = sample("6 M");
        let mut d = Dice(11);
        let mut p = Picture::new(1600, 900, 250);
        for (x, y) in (0..44).flat_map(|y| (0..150).map(move |x| (x * 10 + 20, y * 20 + 10))) {
            for _ in 0..3 {
                let (w, h) = if d.roll(2) == 0 { (2, 12) } else { (8, 2) };
                p.fill((x + d.roll(9 - w), y + d.roll(13 - h)), (w, h), 30);
            }
        }
        assert_eq!(find(&p.gray()), []);
        p.fill((640, 300), (200, 200), 250);
        p.draw(&c, (660, 320), 3.75, INK, false);
        assert_eq!(read(&p.gray()), Ok(text));
    }
    #[test]
    fn where_there_is_none() {
        let mut d = Dice(5);
        let (w, h) = (900, 700);
        let board = |n: usize| (0..w * h).map(|i| if (i % w / n + i / w / n).is_multiple_of(2) { 255 } else { 0 }).collect();
        let noise = (0..w * h).map(|_| d.roll(256) as u8).collect();
        let hard = (0..w * h).map(|_| if d.roll(2) == 0 { 0 } else { 255 }).collect();
        let slope = (0..w * h).map(|i| (i % w * 255 / w) as u8).collect();
        for light in [vec![255; w * h], vec![0; w * h], board(1), board(7), board(40), noise, hard, slope] {
            assert_eq!(read(&Gray { w, h, light: &light }), Err(Unread::NoCode));
        }
        for (w, h) in [(0, 0), (1, 1), (1, 10000), (10000, 1), (21, 21), (40, 3)] {
            assert_eq!(find(&Gray { w, h, light: &vec![0; w * h] }), []);
        }
        assert_eq!(find(&Gray { w: 500, h: 500, light: &[0; 20] }), [], "fewer points than it says");
        assert_eq!(find(&Gray { w: usize::MAX, h: 2, light: &[] }), []);
    }
    /// By hand, as a clock in a test fails at random: `cargo test --release -p smooth-core how_long -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_long_three_screens_take() {
        let (w, h) = (8000, 3000);
        let mut d = Dice(5);
        let time = |name: &str, p: &Picture| {
            let from = std::time::Instant::now();
            let found = find(&p.gray()).len();
            println!("{name}: {found} found, {} ms", from.elapsed().as_millis());
        };
        time("white", &Picture::new(w, h, 255));
        time("noise", &Picture { w, h, light: (0..w * h).map(|_| if d.roll(2) == 0 { 0 } else { 255 }).collect() });
        let mut text = Picture::new(w, h, 255);
        for (x, y) in (0..148).flat_map(|y| (0..790).map(move |x| (x * 10 + 20, y * 20 + 10))) {
            for _ in 0..3 {
                let (w, h) = if d.roll(2) == 0 { (2, 12) } else { (8, 2) };
                text.fill((x + d.roll(9 - w), y + d.roll(13 - h)), (w, h), 30);
            }
        }
        time("text", &text);
        let (c, _) = sample("1 L");
        let mut many = Picture::new(w, h, 255);
        (0..60).flat_map(|y| (0..160).map(move |x| (x * 50, y * 50))).for_each(|at| many.draw(&c, at, 2.0, INK, true));
        time("many codes", &many);
    }
}
