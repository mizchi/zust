// `char::escape_debug` (proc-macro2's `Literal::character`): std's escapes, `\\u{..}` for a control character, the
// soft hyphen and a combining mark, the character itself otherwise; as an iterator (`extend`, `collect`, `count`) and
// with `{}`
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
    let s: String = '\n'.escape_debug().collect();
    println!("{} {} {}", s, 'x'.escape_debug(), '\u{9f}'.escape_debug().count());
}
