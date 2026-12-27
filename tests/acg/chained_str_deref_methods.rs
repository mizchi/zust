use std::borrow::Cow;
use std::ops::Deref;
struct Text<'a>(&'a str);
impl Deref for Text<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        self.0
    }
}
trait Normalize<'s> {
    type Output;
    fn clean(self, ch: char) -> Self::Output;
}
impl<'s> Normalize<'s> for &'s str {
    type Output = Cow<'s, str>;
    fn clean(self, ch: char) -> Self::Output {
        if self.contains(ch) {
            Cow::Owned(self.replace(ch, ""))
        } else {
            Cow::Borrowed(self)
        }
    }
}
fn show(x: &str) {
    println!("{x}");
}
fn main() {
    let text = Text("a-b-c");
    show(&text.clean('x').clean('-'));
    show(&text.clean('-').clean('b'));
    let word: Cow<'_, str> = Cow::Borrowed("good");
    show(&word.clean('o').clean('x'));
}
