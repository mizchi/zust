// Compare names from differently owned tables, then scan a byte suffix.
fn lookup(outer: &[String], own: &[&str]) -> bool {
    own.iter().find(|l| outer.iter().any(|o| o == *l)).is_some()
}

fn has_separator(bytes: &[u8], end: u32) -> bool {
    let ends = || bytes[..end as usize].trim_ascii_end().ends_with(b"::");
    ends()
}

fn main() {
    let s = String::from("outer");
    let b = &"outer";
    let other = &"inner";
    println!("{} {} {} {}", &s == b, b == &s, other != &s, &s != other);
    println!("{}", lookup(&[s], &["another", "outer"]));
    println!("{}", lookup(&[], &["inner"]));
    println!("{}", has_separator(b"::  xx", 4));
    let bytes = b"  !a \n";
    let rest = bytes.trim_ascii_start();
    let rest = rest.strip_prefix(b"!").unwrap_or(rest).trim_ascii_start();
    println!("{}", rest.trim_ascii().starts_with(b"a"));
    println!("{}", " str ".trim_ascii_start().trim_ascii_end());
}
