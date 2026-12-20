// `{:?}` of a HashMap's keys and values (dioxus-signals' panic message), and `std::env::VarError` as an `Error`
use std::collections::HashMap;
use std::error::Error;

fn describe(e: &dyn Error) -> String {
    format!("{e} / {e:?} / {}", e.source().is_none())
}

fn main() {
    let m: HashMap<u8, &str> = [(1, "one")].into_iter().collect();
    println!("{:?} {:?}", m.keys(), m.values());
    let e: Box<dyn Error> = Box::new(std::env::VarError::NotPresent);
    println!("{e}");
    println!("{}", describe(&std::env::VarError::NotUnicode("x".into())));
}
