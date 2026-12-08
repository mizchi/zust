// std's `[S]::join` of elements that are text by `Borrow<str>` (clap's `Vec<Id>`) or `Cow<str>`
use std::borrow::{Borrow, Cow};
#[derive(Clone, Debug)]
struct Id(&'static str);
impl Borrow<str> for Id { fn borrow(&self) -> &str { self.0 } }
fn main() {
    let ids = vec![Id("a"), Id("bb"), Id("c")];
    println!("{}", ids.join(", "));
    let cows: Vec<Cow<'_, str>> = vec![Cow::Borrowed("x"), Cow::Owned("y".to_string())];
    println!("{}", cows.join(" "));
    let arr = [Id("p"), Id("q")];
    println!("{}", arr.join("-"));
}
