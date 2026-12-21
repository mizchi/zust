macro_rules! m {
    ($( $($t:ident)? ),*) => { 0 $( + { $(let _ = stringify!($t);)? 1 } )* };
}
macro_rules! rows {
    ($( $( $t:ident ),* );*) => { 0 $( + { $(let _ = stringify!($t);)* 1 } )* };
}
fn main() {
    println!("{} {} {}", m!(a,), m!(,a), m!(,));
    println!(
        "{} {} {} {}",
        rows!(a; a,b),
        rows!(a; a,b;),
        rows!(a; ; b),
        rows!(;)
    );
}
