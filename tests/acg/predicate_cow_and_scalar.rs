use std::borrow::Cow;

fn sep(c: char) -> bool {
    c == '/' || c == '界'
}

trait Number: Copy + From<u8> {
    type Signed: Ord;
    fn to_signed(self) -> Self::Signed;
}

impl Number for u32 {
    type Signed = i32;
    fn to_signed(self) -> i32 {
        self as i32
    }
}

fn negative<T: Number>(n: T) -> bool {
    n.to_signed() < T::from(0).to_signed()
}

fn level() -> Result<Cow<'static, str>, u8> {
    Ok(Cow::Borrowed("2"))
}

fn main() {
    println!("{:?}", "a/b/c".match_indices(sep).next_back());
    let mut it = "a/文界b/c".match_indices(sep);
    println!(
        "{:?} {:?} {:?} {:?} {:?}",
        it.next_back(),
        it.next(),
        it.next_back(),
        it.next_back(),
        it.next()
    );
    println!("{:?}", "文a界b".matches(sep).next_back());
    let name: Cow<str> = "x".into();
    let owned: Cow<str> = Cow::Owned(String::from("y"));
    println!(
        "{} {} {}",
        PartialEq::eq(&name, &"x"),
        PartialEq::eq(&owned, &"x"),
        owned.eq(&"y")
    );
    println!("{} {}", negative(1u32), negative(u32::MAX));
    println!("{}", level().as_deref().unwrap_or_default());
    let err: Result<Cow<str>, u8> = Err(5);
    println!("{:?}", err.as_deref());
}
