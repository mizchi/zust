// `"a".try_into()` into a String is std's `String::from`: a trait of the program's with a `to_owned` method for str
// does not change it (rustc 1.97 prints "right")
use std::convert::TryInto;
trait Own {
    fn to_owned(&self) -> String;
}
impl Own for str {
    fn to_owned(&self) -> String {
        "wrong".to_string()
    }
}
fn main() {
    let s: String = "right".try_into().unwrap();
    println!("{}", s);
    println!("{}", Own::to_owned("x"));
}
