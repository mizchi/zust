macro_rules! wrapper { () => { stringify!(token) }; }
macro_rules! stringify__zm0 { () => { "user" }; }

fn main() {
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
