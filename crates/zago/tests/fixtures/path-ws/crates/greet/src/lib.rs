mod sep;
use sep::Sep;

fn word_end(s: &str) -> bool { s == "!" }

pub fn greeting(who: &str) -> String {
    let word = if cfg!(feature = "hello") { "hello" } else { "hi" };
    let comma = if Sep::Comma.matches(",") && !Sep::Space.matches(",") { "," } else { ";" };
    let end = Sep::Custom { pick: word_end, len: 1 };
    let s = format!("{word}{comma} {who}{}", if end.matches("?") || sep::len(end) + sep::len(Sep::Space) != 2 { "?" } else { "" });
    if cfg!(feature = "loud") { s.to_uppercase() } else { s }
}
