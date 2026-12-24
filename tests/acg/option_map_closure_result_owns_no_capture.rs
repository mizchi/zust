// A closure given to `Option::map` that formats a captured local into an owned value: the result borrows only
// the option's payload, so it outlives the capture (rustc: no E0373 / E0505)
use std::borrow::Cow;

fn prefixed<'a>(name: Option<&'a str>, prefix: &str) -> Option<Cow<'a, str>> {
    name.map(|n| format!("{prefix}_{n}").into())
}

fn owned_then_dropped<'a>(s: &'a str, p: String) -> Option<Cow<'a, str>> {
    let r = Some(s).map(|x| Cow::Owned(format!("{p}{x}")));
    drop(p);
    r
}

fn borrowed_or_owned<'a>(s: &'a str, p: String) -> Option<Cow<'a, str>> {
    let r: Option<Cow<'a, str>> = Some(s).map(|x| if p.is_empty() { Cow::Borrowed(x) } else { format!("{p}{x}").into() });
    r
}

fn main() {
    let local = String::from("pre");
    let out = prefixed(Some("item"), &local);
    drop(local);
    println!("{:?} {:?}", out, prefixed(None, "x"));
    println!("{:?} {:?}", owned_then_dropped("s", "t".into()), borrowed_or_owned("u", "".into()));
    let r: Result<&str, ()> = Ok("ok");
    let tag = String::from("#");
    let mapped = r.map(|v| format!("{tag}{v}"));
    drop(tag);
    println!("{:?}", mapped);
}
