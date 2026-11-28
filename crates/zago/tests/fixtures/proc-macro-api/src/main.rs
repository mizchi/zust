// proc_macro outside a procedural macro: `is_available()` is false, and its types are there to be named
extern crate proc_macro;

use proc_macro::{Ident, Span};

fn ident_of(s: &str) -> Option<Ident> {
    if proc_macro::is_available() {
        Some(Ident::new(s, Span::call_site()))
    } else {
        None
    }
}

fn main() {
    println!("{}", proc_macro::is_available());
    println!("{}", ident_of("x").is_none());
}
