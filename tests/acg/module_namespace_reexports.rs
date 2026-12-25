mod types {
    pub type T = u32;
}
mod funcs {
    pub fn make() -> u32 {
        9
    }
}
mod forward {
    use crate::types::T;
    use crate::funcs::make as T;
    pub fn pair() -> (T, T) {
        (7, T())
    }
}
mod reverse {
    use crate::funcs::make as T;
    use crate::types::T;
    pub fn pair() -> (T, T) {
        (7, T())
    }
}

mod consumer {
    use crate::facade::f;
    pub fn call() -> u32 {
        f()
    }
}
mod facade {
    pub use crate::first::*;
    pub use crate::middle::f;
}
mod middle {
    pub use crate::alias::f;
}
mod alias {
    pub use crate::second::f;
}
mod first {
    pub fn f() -> u32 {
        1
    }
}
mod second {
    pub fn f() -> u32 {
        2
    }
}

mod values {
    pub fn bar() -> u32 {
        7
    }
}
mod record {
    use crate::values::bar;
    struct S<'a> {
        field: &'a u32,
    }
    pub fn get(bar: u32) -> u32 {
        let s = S { field: &bar };
        *s.field
    }
    pub fn original() -> u32 {
        bar()
    }
}
fn main() {
    println!(
        "{:?} {:?} {}",
        forward::pair(),
        reverse::pair(),
        consumer::call()
    );
    println!("{} {}", record::get(42), record::original());
}
