// `Cow<S>` of a sized type shown as the value it holds (clap's `write!(f, "{}", self.formatted())`, a
// `Cow<StyledStr>`), Display and Debug, Borrowed and Owned
use std::borrow::Cow;
use std::fmt;

#[derive(Clone, Debug)]
struct S(String);

impl fmt::Display for S {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "<{}>", self.0)
    }
}

fn get(s: &S, own: bool) -> Cow<'_, S> {
    if own { Cow::Owned(S(format!("{}!", s.0))) } else { Cow::Borrowed(s) }
}

fn main() {
    let s = S("a".into());
    println!("{} {} {:?} {:?}", get(&s, false), get(&s, true), get(&s, false), get(&s, true));
    let t = get(&s, true).to_string();
    println!("{t} {}", t.len());
}
