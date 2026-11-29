// `char::escape_debug` (proc-macro2's `Literal::character`): std's escapes, `\\u{..}` for a control character, the
// soft hyphen, a combining mark, the zero-width and bidi marks, the non-ASCII spaces and the BOM, the character itself
// otherwise; as an iterator (`extend`, `collect`, `count`) and with `{}`
fn character(ch: char) -> String {
    let mut repr = String::new();
    repr.push('\'');
    if ch == '"' {
        repr.push(ch);
    } else {
        repr.extend(ch.escape_debug());
    }
    repr.push('\'');
    repr
}

fn main() {
    for c in ['a', '\0', '\t', '\r', '\n', '\'', '"', '\\', '\u{1}', '\u{7f}', '\u{85}', '\u{ad}', '\u{301}', 'é', '日', ' ', '~'] {
        print!("{} ", character(c));
    }
    println!();
    // (the zero-width, bidi and separator characters, the non-ASCII spaces, a variation selector, the BOM, a special;
    // and printable ones beside them)
    for c in ['\u{a0}', '\u{2002}', '\u{200b}', '\u{200d}', '\u{200f}', '\u{2010}', '\u{2028}', '\u{202e}', '\u{2030}', '\u{2060}', '\u{2066}', '\u{3000}', '\u{3001}', '\u{fe0f}', '\u{feff}', '\u{fffc}', '\u{fffd}'] {
        print!("{} ", character(c));
    }
    println!();
    let s: String = '\n'.escape_debug().collect();
    println!("{} {} {}", s, 'x'.escape_debug(), '\u{9f}'.escape_debug().count());
}
