mod formatting {
    pub trait Format {
        fn write(&self) -> u32;
        fn value(&self) -> u32;
    }
}

mod implementation {
    use super::formatting::*;
    macro_rules! format {
        () => {
            fn write(&self) -> u32 {
                self.value() + 1
            }
        };
    }
    impl Format for () {
        format!();
        fn value(&self) -> u32 { 41 }
    }
}

fn main() {
    println!("{}", <() as formatting::Format>::write(&()));
}
