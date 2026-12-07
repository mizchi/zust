// `Self` in the bound of an inherent impl's method, `fn contains<T: Into<Self>>` (tokio's Ready)
#[derive(Clone, Copy, PartialEq, Debug)]
struct Ready(usize);
struct Interest(usize);
impl std::ops::BitAnd for Ready {
    type Output = Ready;
    fn bitand(self, o: Ready) -> Ready { Ready(self.0 & o.0) }
}
impl From<Interest> for Ready {
    fn from(i: Interest) -> Ready { Ready(i.0) }
}
impl Ready {
    const READABLE: Ready = Ready(1);
    fn contains<T: Into<Self>>(self, other: T) -> bool {
        let other = other.into();
        (self & other) == other
    }
    fn is_readable(self) -> bool {
        self.contains(Ready::READABLE)
    }
}
fn same<T: Into<T>>(t: T) -> T { t.into() }

fn into_cow(value: impl Into<std::borrow::Cow<'static, str>>) -> std::borrow::Cow<'static, str> {
    value.into()
}
fn main() {
    let r = Ready(3);
    println!("{} {} {}", r.is_readable(), r.contains(Interest(4)), r.contains(Ready(2)));
    println!("{}", same(5u8));
    println!("{} {}", into_cow("borrowed"), into_cow(String::from("owned")));
}
