mod domain {
    #[allow(unused_imports)]
    use std::fmt;

    macro_rules! fmt {
        ($v:expr) => {
            pub const ONE: u32 = $v;
        };
    }

    fmt! { 1 }
}

mod slice {
    macro_rules! fmt {
        ($name:ident: $v:expr;) => {
            pub const $name: u32 = $v;
        };
    }

    fmt! { TWO: 2; }
}

fn main() {
    println!("{} {}", domain::ONE, slice::TWO);
}
