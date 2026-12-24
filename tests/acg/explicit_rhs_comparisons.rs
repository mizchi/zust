use std::cmp::Ordering;

#[derive(Debug)]
struct Text<'a>(&'a str);

impl<'a, 'b> PartialEq<Text<'b>> for Text<'a> {
    fn eq(&self, other: &Text<'b>) -> bool {
        self.0.eq_ignore_ascii_case(other.0)
    }
}

impl<'a, 'b> PartialOrd<Text<'b>> for Text<'a> {
    fn partial_cmp(&self, other: &Text<'b>) -> Option<Ordering> {
        if self == other {
            Some(Ordering::Equal)
        } else {
            other.0.partial_cmp(self.0)
        }
    }
}

#[derive(Debug)]
struct Item<T>(T);

impl<A, B> PartialEq<Item<B>> for Item<A> {
    fn eq(&self, _: &Item<B>) -> bool {
        true
    }
}

impl<A, B> PartialOrd<Item<B>> for Item<A> {
    fn partial_cmp(&self, _: &Item<B>) -> Option<Ordering> {
        None
    }
}

fn main() {
    let a = Text("a");
    let b = Text("b");
    println!("{} {} {} {}", a == Text("A"), a != Text("A"), a < b, &a > &b);
    println!("{} {}", a <= Text("A"), a >= Text("A"));
    println!("{} {} {}", Item(1) == Item(9), Item(1) < Item(2), Item(1) >= Item(0u8));
    assert_eq!(a, Text("A"));
    assert_eq!(Item(1), Item(9));
}
