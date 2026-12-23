#![allow(non_upper_case_globals, non_camel_case_types)]

pub mod link {
    pub const r#type: &str = "link type";
    pub fn r#match() -> u8 {
        1
    }
    pub static r#box: u8 = 2;
    pub type r#struct = u8;
}

pub mod script {
    pub const r#type: &str = "script type";
    pub fn r#match() -> u8 {
        3
    }
    pub static r#box: u8 = 4;
    pub type r#struct = u16;
}

pub mod r#async {
    use crate::link::r#type;
    pub fn get() -> &'static str {
        r#type
    }
}

mod glob {
    use crate::script::*;
    pub fn get() -> &'static str {
        r#type
    }
}

fn main() {
    println!("{} / {}", link::r#type, script::r#type);
    let x: link::r#struct = link::r#match() + link::r#box;
    let y: script::r#struct = script::r#match() as u16 + script::r#box as u16;
    println!("{} {} {} {}", r#async::get(), glob::get(), x, y);
}
