#![allow(deprecated)]
type Count = usize;

mod core {
    pub mod primitive {
        #[allow(non_camel_case_types)]
        pub struct u8;
        impl u8 {
            pub fn max_value() -> u32 { 42 }
        }
    }
}

fn limit(maximum: Option<usize>) -> usize {
    maximum.unwrap_or_else(usize::max_value)
}
fn main() {
    let max_count: fn() -> usize = Count::max_value;
    let min_signed: fn() -> i128 = ::core::primitive::i128::min_value;
    let max_wide = u128::max_value;
    let local_max: fn() -> u32 = core::primitive::u8::max_value;
    let standard_max: fn() -> u8 = ::core::primitive::u8::max_value;
    println!("{} {}", limit(None) == usize::MAX, limit(Some(7)));
    println!("{} {}", max_count() == usize::MAX, min_signed() == i128::MIN);
    println!("{} {}", max_wide() == u128::MAX, i8::min_value() == i8::MIN);
    println!("{} {}", local_max(), standard_max() == u8::MAX);
}
