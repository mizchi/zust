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

trait ByValue {
    fn pick(self) -> u32;
}

impl ByValue for () {
    fn pick(self) -> u32 { 7 }
}

trait ByRef {
    fn pick(&self) -> u32;
    fn run(&self) -> u32;
}

impl ByRef for () {
    fn pick(&self) -> u32 { 42 }
    fn run(&self) -> u32 { ().pick() + self.pick() }
}

fn main() {
    println!("{}", <() as formatting::Format>::write(&()));
    println!("{}", <() as ByRef>::run(&()));
}
