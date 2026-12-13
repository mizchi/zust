macro_rules! prefix {
    () => { concat!("zust", "_ffi_") };
}

#[unsafe(export_name = concat!(prefix!(), stringify!(add)))]
pub extern "C" fn implementation(value: u32) -> u32 {
    value + 1
}

mod foreign {
    unsafe extern "C" {
        #[link_name = concat!(prefix!(), stringify!(add))]
        pub fn formula(value: u32) -> u32;

        #[link_name = concat!("opt", stringify!(ind))]
        pub static INPUT: i32;
    }
}

static CALLBACK: unsafe extern "C" fn(u32) -> u32 = foreign::formula;

fn main() {
    assert_eq!(unsafe { foreign::INPUT }, 1);
    assert_eq!(unsafe { CALLBACK(41) }, 42);
}
