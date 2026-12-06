mod preferences {
    pub mod unicode {
        mod macros {
            mod names {
                #[macro_export]
                macro_rules! make_value {
                    ($name:ident, $value:expr) => {
                        pub const $name: u32 = $value;
                    };
                }
                pub use make_value as make_keyword;
            }
            pub use names::make_keyword;
        }
        pub use macros::*;
    }
}
mod keywords {
    use crate::preferences::unicode::make_keyword;
    make_keyword!(DAY, 42);
}

fn main() {
    println!("{}", keywords::DAY);
}
