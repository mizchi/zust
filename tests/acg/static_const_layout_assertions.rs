macro_rules! assert_layout {
    ($condition:expr) => {{
        let [()] = [(); (true & $condition) as usize];
    }};
}

#[repr(transparent)]
struct Flag(bool);

impl Flag {
    const fn new(value: bool) -> Self {
        assert_layout!(core::mem::align_of::<Flag>() == core::mem::size_of::<Flag>());
        assert_layout!(core::mem::size_of::<Flag>() == core::mem::size_of::<bool>());
        let [(), ()] = [(); 2];
        Self(value)
    }
}

static FLAG: Flag = Flag::new(true);

fn main() {
    assert!(FLAG.0);
}
