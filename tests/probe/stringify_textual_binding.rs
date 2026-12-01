macro_rules! wrapper { () => { stringify!(token) }; }
macro_rules! stringify__zm0 { () => { "user" }; }

macro_rules! pass { ($b:block) => { $b }; }
macro_rules! twice { ($b:block) => {{ pass!($b); pass!($b); }}; }
macro_rules! quote_code { ($b:block) => { ::core::stringify!($b) }; }

fn main() {
    twice!({
        macro_rules! stringify { ($($t:tt)*) => { "forwarded" }; }
        println!("{} {}", stringify!(token), wrapper!());
    });
    let quoted = quote_code!({ macro_rules! stringify { () => { 4 }; } });
    assert!(quoted.contains("stringify") && !quoted.contains("__zm"));
    println!("{} {}", stringify!(unknown!()), wrapper!());
    {
        macro_rules /* gap */ ! /* name */ stringify { ($($t:tt)*) => { "local" }; }
        println!("{} {}", stringify!(unknown!()), wrapper!());
        {
            macro_rules! stringify { ($($t:tt)*) => { "inner" }; }
            println!("{} {}", wrapper!(), ::core::stringify!(unknown!()));
        }
        println!("{}", wrapper!());
    }
    println!("{} {}", wrapper!(), stringify__zm0!());
}
