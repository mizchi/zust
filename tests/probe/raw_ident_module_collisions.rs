// Items named by a raw identifier (`r#type`, `r#match`, `mod r#async`) in two modules: the collision rename writes
// `link__type`, not `link__r#type` (dioxus-html 0.7.10, #2297)
#![allow(non_upper_case_globals, non_camel_case_types)]
pub mod link {
    pub const r#type: &str = "link type";
    pub fn r#match() -> u8 { 1 }
    pub struct r#Self2;
    pub mod r#async { pub fn r#fn() -> u8 { 10 } }
}
pub mod script {
    pub const r#type: &str = "script type";
    pub fn r#match() -> u8 { 2 }
    pub mod r#async { pub fn r#fn() -> u8 { 20 } }
    pub fn both() -> String { format!("{} {}", self::r#type, r#match()) }
}
mod user {
    use super::link::*;
    pub fn read() -> String { format!("{} {}", r#type, r#match()) }
}
use link::r#type as lt;
fn main() {
    println!("{} / {} {} {} {}", link::r#type, script::r#type, lt, link::r#match(), script::r#match());
    println!("{} {} {}", link::r#async::r#fn(), script::r#async::r#fn(), crate::script::r#async::r#fn());
    println!("{} | {}", script::both(), user::read());
}
