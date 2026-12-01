use std::process::{self, abort as stop};

struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        eprintln!("dropped");
    }
}

fn fallible(mode: u8) -> u8 {
    match mode {
        0 => {
            use std::process::abort;
            abort()
        }
        1 => process::abort(),
        2 => stop(),
        3 => ::std::process::abort(),
        _ => mode,
    }
}

fn main() {
    let _guard = Guard;
    eprintln!("before abort");
    let _ = fallible(2);
}
