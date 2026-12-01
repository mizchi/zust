#![allow(macro_expanded_macro_exports_accessed_by_absolute_paths)]
macro_rules! define {
    ($name:ident) => {
        #[macro_export]
        macro_rules! $name { () => { "exported" }; }
        println!("{}", $name!());
    };
}
fn main() {
    macro_rules! stringify { () => { "written" }; }
    println!("{}", stringify!());
    define!(stringify);
    println!("{}", crate::stringify!());
    println!("{}", core::stringify!(unexpanded!()));
}
