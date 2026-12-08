macro_rules! emit {
    ($callback:ident, $name:ident) => {
        $callback!($name);
    };
}

macro_rules! make_number {
    ($name:ident) => {
        fn $name() -> u32 { 19 }
    };
}
emit!(make_number, first);
make_number!(direct_first);

macro_rules! make_number {
    ($name:ident) => {
        fn $name() -> u32 { 23 }
    };
}
emit!(make_number, second);
make_number!(direct_second);

fn main() {
    println!("{} {} {} {}", first(), direct_first(), second(), direct_second());
}
