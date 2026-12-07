struct Checked {
    value: u8,
}

impl Checked {
    fn check(&self) -> Result<(), &'static str> {
        macro_rules! assert {
            ($condition:expr) => {
                if !$condition { return Err("condition"); }
            };
        }
        macro_rules! assert_eq {
            ($left:expr, $right:expr) => {
                if $left != $right { return Err("equality"); }
            };
        }
        assert!(self.value != 0);
        assert_eq!(self.value, 2);
        core::assert_eq!(self.value, 2);
        Ok(())
    }

    fn ordinary(&self) {
        assert!(self.value > 0);
        assert_eq!(self.value, 2);
    }
}

fn main() {
    Checked { value: 2 }.ordinary();
    println!("{:?}", Checked { value: 2 }.check());
    println!("{:?}", Checked { value: 0 }.check());
    println!("{:?}", Checked { value: 1 }.check());
}
