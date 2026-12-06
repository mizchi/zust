use std::path;

mod own {
    pub fn is_separator(c: char) -> bool {
        c == ':'
    }
}

fn main() {
    let separator: fn(char) -> bool = path::is_separator;
    println!(
        "{} {} {} {} {}",
        ::std::path::is_separator('/'),
        separator('\\'),
        path::is_separator('❤'),
        own::is_separator(':'),
        own::is_separator('/')
    );
}
