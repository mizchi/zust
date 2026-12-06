use std::num::Wrapping;

trait Table: 'static {
    const SIZE: usize;
    type Values: 'static;
    const VALUES: &'static Self::Values;
    fn zeros() -> Self::Values;
}

impl Table for Wrapping<u32> {
    const SIZE: usize = 2;
    type Values = [Self; Self::SIZE];
    const VALUES: &'static Self::Values = &[Self(31), Self(32)];

    fn zeros() -> Self::Values {
        [Self(0); Self::SIZE]
    }
}

impl Table for Wrapping<u64> {
    const SIZE: usize = 3;
    type Values = [Self; Self::SIZE];
    const VALUES: &'static Self::Values = &[Self(41), Self(42), Self(43)];

    fn zeros() -> Self::Values {
        [Self(0); Self::SIZE]
    }
}

fn main() {
    let small = <Wrapping<u32> as Table>::VALUES;
    let large = <Wrapping<u64> as Table>::VALUES;
    println!("{} {} {} {}", small.len(), small[1].0, large.len(), large[2].0);
    let small = Wrapping::<u32>::zeros();
    let large = Wrapping::<u64>::zeros();
    println!("{} {} {} {}", small.len(), small[1].0, large.len(), large[2].0);
}
