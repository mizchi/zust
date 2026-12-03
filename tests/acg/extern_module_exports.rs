mod exports {
    #[unsafe(no_mangle)]
    pub extern "C-unwind" fn value(x: u32) -> u32 {
        x + 1
    }

    #[unsafe(export_name = "renamed_value")]
    pub extern "C" fn other_value(x: u32) -> u32 {
        x + 2
    }
}

unsafe extern "C-unwind" {
    fn value(x: u32) -> u32;
}

unsafe extern "C" {
    fn renamed_value(x: u32) -> u32;
}

#[unsafe(export_name = "renamed_entry")]
fn main() {
    assert_eq!(exports::value(1), 2);
    assert_eq!(exports::other_value(2), 4);
    assert_eq!(unsafe { value(2) }, 3);
    assert_eq!(unsafe { renamed_value(3) }, 5);
}
