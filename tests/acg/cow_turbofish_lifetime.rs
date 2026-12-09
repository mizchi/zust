// a std type written with its lifetime in a turbofish: `Cow::<'static, str>::Owned(s)` (axum-core)
use std::borrow::Cow;

fn name(owned: bool) -> Cow<'static, str> {
    if owned {
        Cow::<'static, str>::Owned(String::from("owned"))
    } else {
        Cow::<'static, str>::Borrowed("borrowed")
    }
}

fn main() {
    for owned in [true, false] {
        let c = name(owned);
        let kind = match c {
            Cow::Owned(_) => "Owned",
            Cow::Borrowed(_) => "Borrowed",
        };
        println!("{} {}", kind, c);
    }
}
