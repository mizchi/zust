#![allow(deprecated, non_camel_case_types)]
type Count = usize;
type u32 = u8;

mod core {
    pub mod primitive {
        pub struct u8;
        impl u8 {
            pub fn r#max_value() -> u16 { 42 }
        }
    }
}

fn limit(maximum: Option<usize>) -> usize {
    maximum.unwrap_or_else(usize::r#max_value)
}
fn main() {
    let max_count: fn() -> usize = Count::r#max_value;
    let min_signed: fn() -> i128 = ::core::primitive::i128::r#min_value;
    let max_wide = u128::r#max_value;
    let local_max: fn() -> u16 = core::primitive::u8::r#max_value;
    let standard_max: fn() -> u8 = ::core::primitive::u8::r#max_value;
    let alias_max: fn() -> u8 = u32::r#max_value;
    let primitive_max = ::core::primitive::u32::r#max_value;
    println!("{} {}", limit(None) == usize::MAX, limit(Some(7)));
    println!("{} {}", max_count() == usize::MAX, min_signed() == i128::MIN);
    println!("{} {}", max_wide() == u128::MAX, i8::r#min_value() == i8::MIN);
    println!("{} {}", local_max(), standard_max() == u8::MAX);
    println!("{} {}", alias_max(), primitive_max());
}
