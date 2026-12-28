//! A link as a QR code, for a page and for a terminal.

use std::fmt::Write as _;

use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};

/// The light border a camera needs around it, in squares.
const BORDER: i32 = 4;

/// The code of `text`. What follows its last `#` is written in the denser
/// mode of capitals and digits when it is made of them, as an invitation is.
fn code(text: &str) -> Option<QrCode> {
    let cut = text.rfind('#').map_or(0, |at| at + 1);
    let (start, rest) = text.split_at(cut);
    let mut parts = vec![QrSegment::make_bytes(start.as_bytes())];
    parts.push(if QrSegment::is_alphanumeric(rest) {
        QrSegment::make_alphanumeric(rest)
    } else {
        QrSegment::make_bytes(rest.as_bytes())
    });
    let (least, most) = (Version::MIN, Version::MAX);
    QrCode::encode_segments_advanced(&parts, QrCodeEcc::Low, least, most, None, false).ok()
}

/// `text` as an SVG image, black on white whatever the page's colours: `None`
/// when it is too long for one.
#[must_use]
pub fn svg(text: &str) -> Option<String> {
    let code = code(text)?;
    let side = code.size() + 2 * BORDER;
    let mut squares = String::new();
    for y in 0..code.size() {
        let mut x = 0;
        while x < code.size() {
            let from = x;
            while code.get_module(x, y) {
                x += 1;
            }
            if x > from {
                let (at, down, long) = (from + BORDER, y + BORDER, x - from);
                let _ = write!(squares, "M{at} {down}h{long}v1h-{long}z");
            }
            x += 1;
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" shape-rendering=\"crispEdges\"><path fill=\"#fff\" d=\"M0 0h{side}v{side}H0z\"/><path d=\"{squares}\"/></svg>"
    ))
}

/// `text` in a terminal, two squares a character, black on white by the
/// terminal's own colours: `None` when it is too long for one.
#[must_use]
pub fn terminal(text: &str) -> Option<String> {
    let code = code(text)?;
    let mut out = String::new();
    let dark = |x, y| code.get_module(x, y);
    for y in (-BORDER..code.size() + BORDER).step_by(2) {
        out.push_str("\u{1b}[30;107m");
        for x in -BORDER..code.size() + BORDER {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            });
        }
        out.push_str("\u{1b}[0m\n");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The squares of what [`svg`] draws, read back from the drawing.
    fn drawn(svg: &str) -> Vec<Vec<bool>> {
        let number = |text: &str| -> usize {
            let end = text
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(text.len());
            text[..end].parse().expect("a number")
        };
        let side = number(svg.split("viewBox=\"0 0 ").nth(1).expect("size"));
        let border = usize::try_from(BORDER).expect("small");
        let mut squares = vec![vec![false; side]; side];
        let path = svg.rsplit("d=\"").next().expect("the path");
        for run in path.split('M').skip(1) {
            let (x, rest) = run.split_once(' ').expect("x y");
            let (y, long) = rest.split_once('h').expect("run");
            let (x, y, long) = (number(x), number(y), number(long));
            squares[y][x..x + long].fill(true);
        }
        let inside = border..side - border;
        squares[inside.clone()]
            .iter()
            .map(|row| row[inside.clone()].to_vec())
            .collect()
    }

    /// Multiply in the field of the code's error correction (x^8+x^4+x^3+x^2+1).
    fn times(a: u8, b: u8) -> u8 {
        let (mut a, mut b, mut out) = (u16::from(a), b, 0u16);
        while b > 0 {
            if b & 1 == 1 {
                out ^= a;
            }
            a <<= 1;
            if a & 0x100 != 0 {
                a ^= 0x11d;
            }
            b >>= 1;
        }
        u8::try_from(out).expect("eight bits")
    }

    /// Whether `block`, data then correction, has nothing to correct.
    fn is_whole(block: &[u8], correction: usize) -> bool {
        let mut root = 1;
        (0..correction).all(|_| {
            let value = block.iter().fold(0, |sum, byte| times(sum, root) ^ byte);
            root = times(root, 2);
            value == 0
        })
    }

    /// The blocks of a code of level Low: `(correction, [(count, data)])`,
    /// from the tables of ISO/IEC 18004.
    fn blocks(version: usize) -> (usize, Vec<(usize, usize)>) {
        match version {
            10 => (18, vec![(2, 68), (2, 69)]),
            11 => (20, vec![(4, 81)]),
            12 => (24, vec![(2, 92), (2, 93)]),
            13 => (26, vec![(4, 107)]),
            other => panic!("no table here for version {other}"),
        }
    }

    /// Whether a square belongs to the code's marks and not to what it says.
    fn is_mark(version: usize, x: usize, y: usize) -> bool {
        let size = 17 + 4 * version;
        let corner = |a: usize, b: usize| a < 9 && b < 9;
        let far = size - 8;
        // Three lines of alignment marks, for versions 7 to 13.
        let centres = [6, 6 + (size - 13) / 2, size - 7];
        let near = |at: usize, to: usize| at.abs_diff(to) <= 2;
        let aligned = centres.iter().any(|cx| {
            centres.iter().any(|cy| {
                let on_finder = [(6, 6), (6, size - 7), (size - 7, 6)].contains(&(*cx, *cy));
                !on_finder && near(x, *cx) && near(y, *cy)
            })
        });
        corner(x, y)
            || (x >= far && y < 9)
            || (y >= far && x < 9)
            || x == 6
            || y == 6
            || aligned
            || (version >= 7 && ((x < 6 && y >= size - 11) || (y < 6 && x >= size - 11)))
    }

    fn masked(mask: u8, x: usize, y: usize) -> bool {
        match mask {
            0 => (x + y).is_multiple_of(2),
            1 => y.is_multiple_of(2),
            2 => x.is_multiple_of(3),
            3 => (x + y).is_multiple_of(3),
            4 => (x / 3 + y / 2).is_multiple_of(2),
            5 => (x * y) % 2 + (x * y) % 3 == 0,
            6 => ((x * y) % 2 + (x * y) % 3).is_multiple_of(2),
            _ => ((x + y) % 2 + (x * y) % 3).is_multiple_of(2),
        }
    }

    /// A reader of QR codes of this module's own, from the standard and not
    /// from the crate that draws them: the marks left out, the mask taken off,
    /// the blocks put apart, their correction checked, the letters read.
    fn decoded(squares: &[Vec<bool>]) -> String {
        let size = squares.len();
        let version = (size - 17) / 4;
        // Level and mask, around the first corner, under 101010000010010.
        let format = (0..=5)
            .map(|x| squares[8][x])
            .chain([squares[8][7], squares[8][8], squares[7][8]])
            .chain((0..=5).rev().map(|y| squares[y][8]))
            .fold(0u16, |bits, dark| bits << 1 | u16::from(dark))
            ^ 0b101_0100_0001_0010;
        assert_eq!(format >> 13, 0b01, "the level is not Low");
        let mask = u8::try_from(format >> 10 & 7).expect("three bits");

        let mut bits = Vec::new();
        let mut right = size - 1;
        let mut up = true;
        loop {
            if right == 6 {
                right = 5;
            }
            for step in 0..size {
                let y = if up { size - 1 - step } else { step };
                for x in [right, right - 1] {
                    if !is_mark(version, x, y) {
                        bits.push(squares[y][x] ^ masked(mask, x, y));
                    }
                }
            }
            if right < 2 {
                break;
            }
            right -= 2;
            up = !up;
        }
        let bytes: Vec<u8> = bits
            .as_chunks::<8>()
            .0
            .iter()
            .map(|byte| byte.iter().fold(0, |out, bit| out << 1 | u8::from(*bit)))
            .collect();

        let (correction, groups) = blocks(version);
        let lengths: Vec<usize> = groups
            .iter()
            .flat_map(|(count, data)| vec![*data; *count])
            .collect();
        let mut split: Vec<Vec<u8>> = vec![Vec::new(); lengths.len()];
        let mut next = bytes.into_iter();
        for at in 0..lengths.iter().max().copied().expect("blocks") {
            for (block, length) in split.iter_mut().zip(&lengths) {
                if at < *length {
                    block.push(next.next().expect("data"));
                }
            }
        }
        for _ in 0..correction {
            for block in &mut split {
                block.push(next.next().expect("correction"));
            }
        }
        let mut data = Vec::new();
        for (block, length) in split.iter().zip(&lengths) {
            assert!(is_whole(block, correction), "the correction does not check");
            data.extend_from_slice(&block[..*length]);
        }
        letters(&data)
    }

    /// The segments of the data, of a version from 10 to 26.
    fn letters(data: &[u8]) -> String {
        const LETTERS: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
        let mut at = 0;
        let mut take = |count: usize| {
            let value = (at..at + count).fold(0usize, |out, bit| {
                let byte = data.get(bit / 8).copied().unwrap_or(0);
                out << 1 | usize::from(byte >> (7 - bit % 8) & 1)
            });
            at += count;
            value
        };
        let mut out = String::new();
        loop {
            match take(4) {
                0b0100 => {
                    for _ in 0..take(16) {
                        out.push(char::from(u8::try_from(take(8)).expect("a byte")));
                    }
                }
                0b0010 => {
                    let count = take(11);
                    for _ in 0..count / 2 {
                        let pair = take(11);
                        out.push(char::from(LETTERS[pair / 45]));
                        out.push(char::from(LETTERS[pair % 45]));
                    }
                    if count % 2 == 1 {
                        out.push(char::from(LETTERS[take(6)]));
                    }
                }
                0 => return out,
                mode => panic!("a segment of mode {mode}"),
            }
        }
    }

    /// Read back by a decoder written from the standard, for every length an
    /// invitation takes. Sabotage: swap rows and columns; leave a square out.
    #[test]
    fn a_drawn_code_reads_back_as_its_link() {
        let mut seen = std::collections::BTreeSet::new();
        for length in (330..460).step_by(13) {
            let mut link = "itsanas://join#".to_owned();
            link.extend(
                (0..length).map(|n| char::from(b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[n * 7 % 32])),
            );
            let squares = drawn(&svg(&link).expect("drawn"));
            seen.insert(squares.len());
            assert_eq!(decoded(&squares), link, "{length} letters");
        }
        assert!(seen.len() > 1, "one size alone was read: {seen:?}");
        assert!(svg(&"é".repeat(3000)).is_none(), "too long is no code");
    }

    /// The terminal shows the squares the image does, two rows a line.
    #[test]
    fn the_terminal_draws_the_same_squares() {
        let link = format!("itsanas://join#{}", "7K".repeat(180));
        let squares = drawn(&svg(&link).expect("drawn"));
        let shown = terminal(&link).expect("drawn");
        let lines: Vec<Vec<char>> = shown
            .lines()
            .map(|line| line.replace("\u{1b}[30;107m", "").replace("\u{1b}[0m", ""))
            .map(|line| line.chars().collect())
            .collect();
        let border = usize::try_from(BORDER).expect("small");
        for (y, row) in squares.iter().enumerate() {
            for (x, dark) in row.iter().enumerate() {
                let c = lines[usize::midpoint(y, border)][x + border];
                let top = matches!(c, '\u{2588}' | '\u{2580}');
                let bottom = matches!(c, '\u{2588}' | '\u{2584}');
                let shown = if (y + border) % 2 == 0 { top } else { bottom };
                assert_eq!(shown, *dark, "{x} {y}");
            }
        }
    }
}
