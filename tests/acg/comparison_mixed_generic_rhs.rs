use std::borrow::Cow;

enum Host<T> {
    Domain(T),
    Address(u8),
}

impl<S: PartialEq<T>, T> PartialEq<Host<T>> for Host<S> {
    fn eq(&self, other: &Host<T>) -> bool {
        match (self, other) {
            (Self::Domain(a), Host::Domain(b)) => a == b,
            (Self::Address(a), Host::Address(b)) => a == b,
            _ => false,
        }
    }
}

fn main() {
    let borrowed: Host<Cow<'_, str>> = Host::Domain(Cow::Borrowed("abc"));
    let owned: Host<String> = Host::Domain(String::from("abc"));
    println!("{}", borrowed == Host::Domain("abc".to_string()));
    println!("{}", borrowed != Host::Domain("xyz".to_string()));
    println!("{}", owned == Host::Domain(Cow::Borrowed("abc")));
    println!("{}", borrowed == Host::<String>::Address(1));
}
