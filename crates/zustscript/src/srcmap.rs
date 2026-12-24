//! `--source-map`: which place of the `.zsc` file each piece of the JS is from (`x.js.map`, version 3).
//!
//! The emitter puts a mark, two characters no program of this file has, before the JS of an expression
//! ([`Marks::before`]). The JS is pieced together from strings, so a place in it is known only when all of it is there:
//! then [`split`] takes the marks out and writes down where they were.

use crate::ast::Pos;
use std::fmt::Write;

/// Characters a mark can be of, 4096 from each of these on. (They are letters, rare CJK ones: to what looks at a piece
/// of JS, a marked name is a name still)
const BLOCKS: [u32; 3] = [0x30000, 0x2d000, 0x2a700];
const DIGITS: u32 = 4096;

pub struct Marks {
    base: u32,
    at: Vec<Pos>,
}

impl Marks {
    /// `program`: all the JS can have text from. None: it uses characters of every block
    pub fn new(program: &dyn std::fmt::Debug) -> Option<Marks> {
        struct Used([bool; BLOCKS.len()]);
        impl std::fmt::Write for Used {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                // (below: two and three bytes in UTF-8)
                if s.bytes().any(|b| b >= 0xf0) {
                    for c in s.chars() {
                        BLOCKS.iter().zip(&mut self.0).for_each(|(b, used)| *used |= (*b..b + DIGITS).contains(&(c as u32)));
                    }
                }
                Ok(())
            }
        }
        let mut used = Used(Default::default());
        let _ = write!(used, "{program:?}");
        let base = BLOCKS.iter().zip(used.0).find(|(_, used)| !used)?.0;
        Some(Marks { base: *base, at: vec![] })
    }

    /// `s` with a mark at its byte `k`: what follows is from `pos`
    pub fn before(&mut self, s: &str, k: usize, pos: Pos) -> String {
        let n = self.at.len() as u32;
        // (a place the compiler made up, or a file of some million expressions)
        if pos.line == 0 || n >= DIGITS * DIGITS {
            return s.to_string();
        }
        self.at.push(pos);
        let digit = |x: u32| char::from_u32(self.base + x).unwrap();
        format!("{}{}{}{}", &s[..k], digit(n / DIGITS), digit(n % DIGITS), &s[k..])
    }

    fn digit(&self, c: char) -> Option<usize> {
        (c as u32).checked_sub(self.base).filter(|d| *d < DIGITS).map(|d| d as usize)
    }
}

/// The module's body without the marks, and its `mappings`. `src`: the .zsc file
pub fn split(js: &str, marks: &Marks, src: &str) -> (String, String) {
    let lines: Vec<&str> = src.split('\n').collect();
    // (a map counts lines from 0, and UTF-16 units)
    let place = |p: Pos| {
        let line = p.line as i64 - 1;
        (line, lines.get(line as usize).map_or(0, |l| l.chars().take(p.col as usize).map(|c| c.len_utf16() as i64).sum()))
    };
    let (mut out, mut maps) = (String::with_capacity(js.len()), String::new());
    let mut before = (0, 0);
    // (what comes after all marks is no code of the file: without this it would be of the last one)
    let end = js.char_indices().filter(|(_, c)| marks.digit(*c).is_some()).last().map_or(0, |(k, _)| k);
    let mut ended = end == 0;
    let mut start = 0;
    for (k, line) in js.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
            maps.push(';');
        }
        if !ended && start > end {
            ended = true;
            maps.push('A');
        }
        start += line.len() + 1;
        let (mut col, mut last, mut first) = (0, 0, true);
        // (a line starts where its first mark says: a breakpoint is at a whole statement)
        let indent = line.chars().take_while(|c| *c == ' ').count() as i64;
        let mut cs = line.chars();
        while let Some(c) = cs.next() {
            let Some(hi) = marks.digit(c) else {
                out.push(c);
                col += c.len_utf16() as i64;
                continue;
            };
            let lo = cs.next().and_then(|c| marks.digit(c)).expect("a mark is two characters");
            let at = place(marks.at[hi * DIGITS as usize + lo]);
            for col in if first && col > indent { vec![indent, col] } else { vec![col] } {
                if !first {
                    maps.push(',');
                }
                for n in [col - last, 0, at.0 - before.0, at.1 - before.1] {
                    vlq(n, &mut maps);
                }
                (first, last, before) = (false, col, at);
            }
        }
    }
    (out, maps)
}

fn vlq(n: i64, out: &mut String) {
    let mut v = n.unsigned_abs() << 1 | (n < 0) as u64;
    loop {
        let more = v >= 32;
        out.push(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[(v as usize & 31) | (more as usize) << 5] as char);
        v >>= 5;
        if !more {
            break;
        }
    }
}

/// A path as a relative URL
pub fn url(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/._-~$@+,()".contains(&b) { out.push(b as char) } else { write!(out, "%{b:02X}").unwrap() }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_come_out_as_mappings() {
        let mut m = Marks::new(&"x").unwrap();
        let p = |line, col| Pos { line, col };
        let a = m.before("f(b)", 0, p(2, 2));
        let js = format!("// head\n  return {a};\n}}\nend\n");
        // (the column in the source is after a character of two UTF-16 units)
        assert_eq!(split(&js, &m, "x\n𝒳 f"), ("// head\n  return f(b);\n}\nend\n".into(), ";EACG,OAAA;A;;".into()));
        assert_eq!(m.before("f", 0, Pos::default()), "f");
        assert_eq!(split("f\n", &Marks::new(&"").unwrap(), ""), ("f\n".into(), ";".into()));
    }

    #[test]
    fn a_mark_is_of_no_character_of_the_program() {
        for (s, base) in [("漢字 😀", Some(0x30000)), ("\u{30ede}", Some(0x2d000)), ("\u{30ede}\u{2d001}", Some(0x2a700)), ("\u{30ede}\u{2d001}\u{2a701}", None)] {
            assert_eq!(Marks::new(&[s]).map(|m| m.base), base, "{s}");
        }
    }

    #[test]
    fn numbers_are_written_in_base_64() {
        for (n, s) in [(0, "A"), (-1, "D"), (15, "e"), (16, "gB"), (-1000, "x+B")] {
            let mut o = String::new();
            vlq(n, &mut o);
            assert_eq!(o, s);
        }
    }
}
