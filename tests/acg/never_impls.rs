// core's impls for `!` and TryFromIntError's From<!>, as bounds
fn error<X: std::error::Error>() -> &'static str { "Error" }
fn not<X: std::ops::Not>() -> &'static str { "Not" }
fn term<X: std::process::Termination>() -> &'static str { "Termination" }
fn as_ref<X: AsRef<str>>() -> &'static str { "AsRef<str>" }
fn as_mut<X: AsMut<[u8]>>() -> &'static str { "AsMut<[u8]>" }
fn from_never<X: From<!>>() -> &'static str { "From<!>" }

fn main() {
    println!("{} {} {}", error::<!>(), not::<!>(), term::<!>());
    println!("{} {}", as_ref::<!>(), as_mut::<!>());
    println!("{}", from_never::<std::num::TryFromIntError>());
}
