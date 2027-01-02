//! What a QR code says, from its squares, by ISO/IEC 18004: all 40 versions and four levels of error correction. Where it cannot be
//! sure it says nothing. Half an address is worse than none.
use crate::qr::{self, masked, times, Code};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    NoCode,
    /// More is missing than can be put right.
    Damaged,
    /// In a way that is not known here, such as one part of several.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    L,
    M,
    Q,
    H,
}
impl Level {
    const ALL: [Level; 4] = [Level::L, Level::M, Level::Q, Level::H];
    fn bits(self) -> u32 {
        [1, 0, 3, 2][self as usize]
    }
}

/// Codewords for error correction in each block, by level and version.
const CHECKS: [[u8; 40]; 4] = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
/// And the number of blocks.
const BLOCKS: [[u8; 40]; 4] = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

/// What a code says.
pub fn read(c: &Code) -> Result<String, Unread> {
    let version = c.size.checked_sub(17).filter(|n| n.is_multiple_of(4) && (1..=40).contains(&(n / 4))).ok_or(Unread::NoCode)? / 4;
    let (level, mask) = format(c).ok_or(Unread::Damaged)?;
    if version >= 7 && !is_version(c, version) {
        return Err(Unread::Damaged);
    }
    let data = mended(&words(c, version, mask), version, level).ok_or(Unread::Damaged)?;
    text(&data, version)
}

/// The remainder that makes `bits` a valid word of these codes.
fn with_rest(bits: u32, more: u32, by: u32) -> u32 {
    let top = 1 << more;
    let rest = (0..more).fold(bits, |r, _| if r << 1 & top != 0 { r << 1 ^ by } else { r << 1 });
    bits << more | rest & (top - 1)
}
/// The level and the mask are written twice. The copy that is closest to something valid counts.
fn format(c: &Code) -> Option<(Level, usize)> {
    let n = c.size;
    let near = |i: usize| match i {
        0..=5 => (8, i),
        6 => (8, 7),
        7 => (8, 8),
        8 => (7, 8),
        _ => (14 - i, 8),
    };
    let far = |i: usize| if i < 8 { (n - 1 - i, 8) } else { (8, n - 15 + i) };
    let take = |at: &dyn Fn(usize) -> (usize, usize)| (0..15).fold(0u32, |b, i| b | (c.dark(at(i).0, at(i).1) as u32) << i);
    let copies = [take(&near), take(&far)];
    let all = Level::ALL.into_iter().flat_map(|l| (0..8).map(move |m| (l, m)));
    let all = all.map(|(l, m)| {
        let word = with_rest(l.bits() << 3 | m as u32, 10, 0x537) ^ 0x5412;
        (copies.iter().map(|c| (c ^ word).count_ones()).min().unwrap_or(15), (l, m))
    });
    all.min_by_key(|a| a.0).filter(|a| a.0 <= 3).map(|a| a.1)
}
/// From version 7 on a code says its version, also twice. That shows whether it was measured right.
fn is_version(c: &Code, version: usize) -> bool {
    let word = with_rest(version as u32, 12, 0x1f25);
    let at = |i: usize| (c.size - 11 + i % 3, i / 3);
    let copies = [false, true].map(|turned| {
        (0..18).fold(0u32, |b, i| {
            let (x, y) = at(i);
            b | (if turned { c.dark(y, x) } else { c.dark(x, y) } as u32) << i
        })
    });
    copies.iter().any(|c| (c ^ word).count_ones() <= 3)
}
/// Up and down in pairs of columns from the right, around the frame.
fn words(c: &Code, version: usize, mask: usize) -> Vec<u8> {
    let (n, frame) = (c.size, qr::frame(version));
    let mut bits = Vec::with_capacity(qr::squares(version));
    // The dotted line down takes a column for itself.
    let pairs = (1..n).rev().filter(|x| if *x > 6 { x % 2 == 0 } else { x % 2 == 1 });
    for (k, right) in pairs.enumerate() {
        for i in 0..n {
            let y = if k % 2 == 0 { n - 1 - i } else { i };
            bits.extend([right, right - 1].into_iter().filter(|x| !frame[y * n + x]).map(|x| c.dark(x, y) ^ masked(mask, x, y)));
        }
    }
    bits.as_chunks::<8>().0.iter().map(|b| b.iter().fold(0, |w, on| w << 1 | *on as u8)).collect()
}

/// The blocks are woven into one another, and the last ones may be a word longer. Returns the data of all of them, mended.
fn mended(words: &[u8], version: usize, level: Level) -> Option<Vec<u8>> {
    let (checks, blocks) = (CHECKS[level as usize][version - 1] as usize, BLOCKS[level as usize][version - 1] as usize);
    let data = words.len().checked_sub(checks * blocks)?;
    let (short, long) = (data / blocks, data % blocks);
    // In the smallest codes some of the checks are there to notice what is wrong, not to mend it.
    let notice = match (version, level) {
        (1, Level::L) => 3,
        (1, Level::M) | (2, Level::L) => 2,
        (1, _) | (3, Level::L) => 1,
        _ => 0,
    };
    let mut out = Vec::with_capacity(data);
    for b in 0..blocks {
        let last = (b >= blocks - long).then(|| short * blocks + b - (blocks - long));
        let own = (0..short).map(|i| i * blocks + b).chain(last);
        let mut block: Vec<u8> = own.chain((0..checks).map(|i| data + i * blocks + b)).map(|i| words.get(i).copied()).collect::<Option<_>>()?;
        if !mend(&mut block, checks, (checks - notice) / 2) {
            return None;
        }
        block.truncate(block.len() - checks);
        out.extend(block);
    }
    Some(out)
}

/// Powers of two in the field, twice around, and which power a number is.
const POWERS: ([u8; 510], [u8; 256]) = {
    let (mut power, mut log) = ([0u8; 510], [0u8; 256]);
    let (mut i, mut x) = (0, 1u8);
    while i < 255 {
        (power[i], power[i + 255], log[x as usize]) = (x, x, i as u8);
        x = times(x, 2);
        i += 1;
    }
    (power, log)
};
fn by(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    POWERS.0[POWERS.1[a as usize] as usize + POWERS.1[b as usize] as usize]
}
/// `b` is not 0.
fn over(a: u8, b: u8) -> u8 {
    by(a, POWERS.0[255 - POWERS.1[b as usize] as usize])
}
/// The value of a polynomial, its highest power first.
fn value<'a>(all: impl Iterator<Item = &'a u8>, x: u8) -> u8 {
    all.fold(0, |z, c| by(z, x) ^ c)
}
/// What is wrong with a block: all zeros if nothing is.
fn signs(block: &[u8], checks: usize) -> Vec<u8> {
    (0..checks).map(|i| value(block.iter(), POWERS.0[i])).collect()
}
/// Put up to `most` wrong words right (Reed-Solomon). `false` if it is not certain that they all are.
fn mend(block: &mut [u8], checks: usize, most: usize) -> bool {
    let wrong = signs(block, checks);
    if wrong.iter().all(|s| *s == 0) {
        return true;
    }
    // Berlekamp and Massey: the shortest polynomial that explains them. Its lowest power comes first.
    let (mut places, mut before) = (vec![1u8], vec![1u8]);
    let (mut count, mut gap, mut last) = (0, 1, 1u8);
    for n in 0..checks {
        let off = (0..=count.min(places.len() - 1)).fold(0, |d, i| d ^ by(places[i], wrong[n - i]));
        if off == 0 {
            gap += 1;
            continue;
        }
        let (kept, k) = (places.clone(), over(off, last));
        places.resize(places.len().max(before.len() + gap), 0);
        before.iter().enumerate().for_each(|(i, c)| places[i + gap] ^= by(k, *c));
        if 2 * count <= n {
            (count, before, last, gap) = (n + 1 - count, kept, off, 1);
        } else {
            gap += 1;
        }
    }
    if count > most {
        return false;
    }
    // Forney: how wrong each of them is. Of the product only the powers below the number of checks count.
    let size: Vec<u8> = (0..checks).map(|n| (0..=n.min(places.len() - 1)).fold(0, |v, i| v ^ by(places[i], wrong[n - i]))).collect();
    let mut found = 0;
    for at in 0..block.len() {
        let power = block.len() - 1 - at;
        let (x, back) = (POWERS.0[power % 255], POWERS.0[(255 - power % 255) % 255]);
        if value(places.iter().rev(), back) != 0 {
            continue;
        }
        // Only the odd powers are left of a derivative here.
        let slope = (1..places.len()).step_by(2).fold(0, |v, i| v ^ by(places[i], (1..i).fold(1, |p, _| by(p, back))));
        if slope == 0 {
            return false;
        }
        block[at] ^= by(x, over(value(size.iter().rev(), back), slope));
        found += 1;
    }
    // Without the second look, a code that is too damaged would say something wrong.
    found == count && signs(block, checks).iter().all(|s| *s == 0)
}

/// The data as bits. Any number of them may be asked for, also more than there are.
struct Bits<'a>(&'a [u8], usize);
impl Bits<'_> {
    fn left(&self) -> usize {
        self.0.len() * 8 - self.1
    }
    fn take(&mut self, n: usize) -> Option<usize> {
        if self.left() < n {
            return None;
        }
        let out = (self.1..self.1 + n).fold(0, |v, i| v << 1 | (self.0[i / 8] >> (7 - i % 8) & 1) as usize);
        self.1 += n;
        Some(out)
    }
}
fn text(data: &[u8], version: usize) -> Result<String, Unread> {
    const LETTERS: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    let mut bits = Bits(data, 0);
    // How long the length is depends on how large the code is.
    let wide = |sizes: [usize; 3]| sizes[if version < 10 { 0 } else { (version >= 27) as usize + 1 }];
    let (mut out, mut bytes, mut set) = (String::new(), vec![], None);
    while bits.left() >= 4 {
        // What is announced and does not come means that it was not read right.
        let mut take = |n: usize| bits.take(n).ok_or(Unread::Damaged);
        match take(4)? {
            0 => break,
            1 => {
                let n = take(wide([10, 12, 14]))?;
                for i in (0..n).step_by(3) {
                    let digits = (n - i).min(3);
                    let v = take([4, 7, 10][digits - 1])?;
                    if v >= 10usize.pow(digits as u32) {
                        return Err(Unread::Damaged);
                    }
                    bytes.extend(format!("{v:0digits$}").bytes());
                }
            }
            2 => {
                let n = take(wide([9, 11, 13]))?;
                for i in (0..n).step_by(2) {
                    let pair = n - i > 1;
                    let v = take(if pair { 11 } else { 6 })?;
                    let both = if pair { [Some(v / 45), Some(v % 45)] } else { [None, Some(v)] };
                    for l in both.into_iter().flatten() {
                        bytes.push(*LETTERS.get(l).ok_or(Unread::Damaged)?);
                    }
                }
            }
            4 => {
                let n = take(wide([8, 16, 16]))?;
                for _ in 0..n {
                    bytes.push(take(8)? as u8);
                }
            }
            7 => {
                let first = take(8)?;
                let number = match first {
                    0..128 => first,
                    128..192 => (first & 63) << 8 | take(8)?,
                    192..224 => (first & 31) << 16 | take(16)?,
                    _ => return Err(Unread::Damaged),
                };
                out += &decoded(&std::mem::take(&mut bytes), set)?;
                set = Some(number);
            }
            _ => return Err(Unread::Unknown),
        }
    }
    out += &decoded(&bytes, set)?;
    Ok(out)
}
/// The standard says Latin letters unless told otherwise, but most codes are made with UTF-8 and do not say so.
fn decoded(bytes: &[u8], set: Option<usize>) -> Result<String, Unread> {
    let latin = || bytes.iter().map(|b| *b as char).collect::<String>();
    match (set, std::str::from_utf8(bytes)) {
        (None | Some(26), Ok(t)) => Ok(t.into()),
        (None | Some(1 | 3), _) => Ok(latin()),
        (Some(27), Ok(t)) if t.is_ascii() => Ok(t.into()),
        (Some(26 | 27), _) => Err(Unread::Damaged),
        _ if bytes.is_empty() => Ok(String::new()),
        _ => Err(Unread::Unknown),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Small and repeatable (xorshift).
    pub(crate) struct Dice(pub u64);
    impl Dice {
        pub(crate) fn roll(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n.max(1) as u64) as usize
        }
    }
    /// Codes that another tool made, with what they say. Ours reading only what ours wrote would not show a mistake made twice.
    pub(crate) fn samples() -> Vec<(String, Code, String)> {
        let one = |block: &str| {
            let (head, rows) = block.split_once('\n')?;
            let [_, _, kind, n] = head.split(' ').collect::<Vec<_>>()[..] else { return None };
            let n: usize = n.parse().ok()?;
            let counted = |start: &str, end: char| start.chars().chain((0..n).flat_map(|i| format!("{i}{end}").chars().collect::<Vec<_>>())).take(n).collect();
            let text = match kind {
                "d" => (0..n).map(|i| char::from(b'0' + (i * i / 7 % 10) as u8)).collect(),
                "l" => counted("HTTPS://EXAMPLE.COM/", ':'),
                _ => counted("https://example.com/?", '.'),
            };
            let code = Code::new(rows.lines().count(), rows.lines().flat_map(|l| l.bytes().map(|b| b == b'#')).collect())?;
            Some((head.to_string(), code, text))
        };
        include_str!("../tests/qr.txt").split("\n\n").skip(1).map(|b| one(b).unwrap()).collect()
    }
    pub(crate) fn sample(head: &str) -> (Code, String) {
        samples().into_iter().find(|s| s.0.starts_with(head)).map(|s| (s.1, s.2)).unwrap()
    }
    fn with(c: &Code, other: impl Fn(usize, usize) -> bool) -> Code {
        Code::new(c.size, (0..c.size * c.size).map(|i| (i % c.size, i / c.size)).map(|(x, y)| c.dark(x, y) != other(x, y)).collect()).unwrap()
    }
    #[test]
    fn codes_of_another_tool_are_read() {
        let all = samples();
        assert_eq!(all.len(), 28);
        for (head, code, text) in all {
            assert_eq!(read(&code), Ok(text), "{head}");
        }
    }
    #[test]
    fn our_own_are_read_too() {
        for n in [0, 1, 17, 200, 858] {
            let text = "zażółć ".repeat(n).chars().take(n / 2).collect::<String>();
            assert_eq!(read(&qr::code(&text).unwrap()), Ok(text));
        }
    }
    #[test]
    fn every_row_of_the_table_leaves_as_much_for_data_as_the_standard_says() {
        const DATA: [[usize; 40]; 4] = [
            [
                19, 34, 55, 80, 108, 136, 156, 194, 232, 274, 324, 370, 428, 461, 523, 589, 647, 721, 795, 861, 932, 1006, 1094, 1174, 1276, 1370, 1468, 1531, 1631, 1735, 1843, 1955, 2071, 2191,
                2306, 2434, 2566, 2702, 2812, 2956,
            ],
            [
                16, 28, 44, 64, 86, 108, 124, 154, 182, 216, 254, 290, 334, 365, 415, 453, 507, 563, 627, 669, 714, 782, 860, 914, 1000, 1062, 1128, 1193, 1267, 1373, 1455, 1541, 1631, 1725, 1812,
                1914, 1992, 2102, 2216, 2334,
            ],
            [
                13, 22, 34, 48, 62, 76, 88, 110, 132, 154, 180, 206, 244, 261, 295, 325, 367, 397, 445, 485, 512, 568, 614, 664, 718, 754, 808, 871, 911, 985, 1033, 1115, 1171, 1231, 1286, 1354,
                1426, 1502, 1582, 1666,
            ],
            [
                9, 16, 26, 36, 46, 60, 66, 86, 100, 122, 140, 158, 180, 197, 223, 253, 283, 313, 341, 385, 406, 442, 464, 514, 538, 596, 628, 661, 701, 745, 793, 845, 901, 961, 986, 1054, 1096, 1142,
                1222, 1276,
            ],
        ];
        for (level, v) in (0..4).flat_map(|l| (0..40).map(move |v| (l, v))) {
            let (checks, blocks) = (CHECKS[level][v] as usize, BLOCKS[level][v] as usize);
            assert_eq!(qr::squares(v + 1) / 8 - checks * blocks, DATA[level][v], "version {} level {level}", v + 1);
            assert!(DATA[level][v].div_ceil(blocks) + checks <= 255);
            assert_eq!(qr::frame(v + 1).iter().filter(|f| !**f).count(), qr::squares(v + 1));
        }
    }
    #[test]
    fn the_level_and_the_mask_survive_three_wrong_squares() {
        // One in the corner at the left, the other split between the other two corners.
        let near = |x: usize, y: usize| (x == 8 && y < 9 && y != 6) || (y == 8 && x < 8 && x != 6);
        let far = |x: usize, y: usize| (y == 8 && x >= 13) || (x == 8 && y >= 14);
        for (level, mask) in Level::ALL.into_iter().flat_map(|l| (0..8).map(move |m| (l, m))) {
            let word = with_rest(level.bits() << 3 | mask as u32, 10, 0x537) ^ 0x5412;
            let order = |i: usize| if i < 8 { (20 - i, 8) } else { (8, 6 + i) };
            let blank = Code::new(21, vec![false; 441]).unwrap();
            let c = with(&blank, |x, y| (0..15).any(|i| order(i) == (x, y) && word >> i & 1 == 1));
            assert_eq!(format(&c), Some((level, mask)));
            for wrong in [1, 2, 3] {
                assert_eq!(format(&with(&c, |x, y| (0..wrong).any(|i| order(i * 4 + 1) == (x, y)))), Some((level, mask)), "{wrong} wrong");
            }
        }
        let (c, text) = sample("2 M");
        assert_eq!(read(&with(&c, |x, y| near(x, y) && (x + y) % 2 == 0)), Ok(text.clone()), "the other copy is enough");
        assert_eq!(read(&with(&c, |x, y| far(x, y) && (x + y) % 2 == 0)), Ok(text));
        // Seven wrong in a word that is seven away from every other can still be something else, but then the rest does not fit.
        assert!(read(&with(&c, |x, y| (near(x, y) || far(x, y)) && (x + y) % 2 == 0)).is_err());
    }
    #[test]
    fn a_size_that_does_not_exist_is_not_a_code() {
        for n in [0, 1, 17, 20, 22, 181] {
            assert_eq!(read(&Code::new(n, vec![true; n * n]).unwrap()), Err(Unread::NoCode));
        }
        assert_eq!(Code::new(21, vec![]), None);
        assert!(read(&Code::new(21, vec![false; 441]).unwrap()).is_err());
        // The version that is written in it is another one.
        let (c, _) = sample("7 M");
        assert_eq!(read(&with(&c, |x, y| ((34..37).contains(&x) && y < 6) || ((34..37).contains(&y) && x < 6))), Err(Unread::Damaged));
    }
    #[test]
    fn what_is_wrong_is_put_right_or_not_read_at_all() {
        let mut d = Dice(7);
        for checks in [7usize, 10, 13, 17, 18, 22, 28, 30] {
            let most = checks / 2;
            for round in 0..300 {
                // Zeros are a valid block, and so is any one made by the writer: take one through its own code.
                let data: Vec<u8> = (0..20 + d.roll(90)).map(|_| d.roll(256) as u8).collect();
                let whole = qr::with_checks(&data, checks);
                let mut block = whole.clone();
                assert!(mend(&mut block, checks, most) && block == whole, "nothing was wrong");
                let wrong = if round % 3 == 0 { most + 1 } else { 1 + round % most };
                let mut left: Vec<usize> = (if round % 5 == 0 && wrong <= checks { data.len() } else { 0 }..whole.len()).collect();
                for _ in 0..wrong {
                    let at = left.swap_remove(d.roll(left.len()));
                    block[at] ^= 1 + d.roll(255) as u8;
                }
                let mended = mend(&mut block, checks, most);
                if wrong <= most {
                    assert!(mended && block == whole, "{wrong} of {checks}");
                } else if mended {
                    // Further from what it was than can be mended, it may be as near to something else. Rare, and still a valid block.
                    assert!(signs(&block, checks).iter().all(|s| *s == 0));
                }
            }
        }
    }
    #[test]
    fn a_damaged_code_never_says_something_else() {
        let mut d = Dice(3);
        let mut read_all = 0;
        for (head, code, text) in samples().into_iter().filter(|s| s.1.size < 60) {
            for round in 0..60 {
                let wrong: Vec<(usize, usize)> = (0..round * code.size / 20).map(|_| (d.roll(code.size), d.roll(code.size))).collect();
                match read(&with(&code, |x, y| wrong.contains(&(x, y)))) {
                    Ok(t) => {
                        assert_eq!(t, text, "{head}");
                        read_all += 1;
                    }
                    Err(e) => assert_eq!(e, Unread::Damaged, "{head}"),
                }
            }
        }
        assert!(read_all > 200, "{read_all}");
    }

    /// Words from bits, written as (value, how many).
    fn data(parts: &[(usize, usize)]) -> Vec<u8> {
        let mut bits: Vec<usize> = parts.iter().flat_map(|(v, n)| (0..*n).rev().map(move |i| v >> i & 1)).collect();
        bits.resize(bits.len().next_multiple_of(8), 0);
        bits.chunks(8).map(|c| c.iter().fold(0, |b, on| b << 1 | *on as u8)).collect()
    }
    fn bytes(b: &[u8]) -> Vec<(usize, usize)> {
        [(4, 4), (b.len(), 8)].into_iter().chain(b.iter().map(|b| (*b as usize, 8))).collect()
    }
    fn said(parts: &[(usize, usize)]) -> Result<String, Unread> {
        text(&data(parts), 1)
    }
    #[test]
    fn digits_and_letters() {
        assert_eq!(said(&[(1, 4), (1, 10), (0, 4)]).unwrap(), "0");
        assert_eq!(said(&[(1, 4), (2, 10), (1, 7)]).unwrap(), "01");
        assert_eq!(said(&[(1, 4), (3, 10), (12, 10)]).unwrap(), "012");
        assert_eq!(said(&[(1, 4), (4, 10), (0, 10), (7, 4)]).unwrap(), "0007");
        assert_eq!(said(&[(1, 4), (3, 10), (1000, 10)]), Err(Unread::Damaged));
        let pairs: Vec<(usize, usize)> = [(2, 4), (45, 9)].into_iter().chain((0..22).map(|i| (i * 2 * 45 + i * 2 + 1, 11))).chain([(44, 6)]).collect();
        assert_eq!(said(&pairs).unwrap(), "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:");
        assert_eq!(said(&[(2, 4), (1, 9), (45, 6)]), Err(Unread::Damaged));
        assert_eq!(said(&[(2, 4), (2, 9), (2047, 11)]), Err(Unread::Damaged));
    }
    #[test]
    fn bytes_are_utf_8_or_latin() {
        for t in ["Zażółć", "日本語", "😀 x", ""] {
            assert_eq!(said(&bytes(t.as_bytes())).unwrap(), t);
        }
        assert_eq!(said(&bytes(b"caf\xe9")).unwrap(), "café");
        let named = |set: &[(usize, usize)], b: &[u8]| said(&[&[(7, 4)], set, &bytes(b)].concat());
        assert_eq!(named(&[(26, 8)], "é".as_bytes()).unwrap(), "é");
        assert_eq!(named(&[(3, 8)], "é".as_bytes()).unwrap(), "Ã©");
        assert_eq!(named(&[(26, 8)], b"\xe9"), Err(Unread::Damaged));
        assert_eq!(named(&[(20, 8)], b"\x82\xa0"), Err(Unread::Unknown), "not guessed");
        assert_eq!(named(&[(0b10, 2), (26, 14)], "é".as_bytes()).unwrap(), "é");
        assert_eq!(named(&[(0b110, 3), (26, 21)], "é".as_bytes()).unwrap(), "é");
    }
    #[test]
    fn parts_follow_one_another_and_end() {
        let mixed = [&[(2, 4), (2, 9), (10 * 45 + 11, 11), (1, 4), (3, 10), (7, 10)], &bytes("é".as_bytes())[..], &[(0, 4), (0xec, 8), (0x11, 8)]].concat();
        assert_eq!(said(&mixed).unwrap(), "AB007é");
        // One character may be split between two of them.
        assert_eq!(said(&[bytes(&[0xc3]), bytes(&[0xa9])].concat()).unwrap(), "é");
        assert_eq!(text(&[], 1).unwrap(), "");
        assert_eq!(said(&[(0, 4)]).unwrap(), "");
    }
    #[test]
    fn half_a_text_is_none() {
        assert_eq!(said(&[(4, 4), (200, 8), (65, 8), (66, 8)]), Err(Unread::Damaged));
        assert_eq!(said(&[(1, 4), (1023, 10), (1, 10)]), Err(Unread::Damaged));
        assert_eq!(said(&[(2, 4), (511, 9)]), Err(Unread::Damaged));
        assert_eq!(said(&[(4, 4)]), Err(Unread::Damaged));
        assert_eq!(said(&[(7, 4), (255, 8)]), Err(Unread::Damaged));
        for kind in [3, 5, 8, 9, 13, 15] {
            assert_eq!(said(&[&bytes(b"https://bank")[..], &[(kind, 4), (1, 16)]].concat()), Err(Unread::Unknown), "one of several parts, or Japanese");
        }
    }
}
