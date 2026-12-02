enum Choice {
    Hit = 1,
}
use Choice::Hit as selected;

mod values {
    pub const selected: u8 = 2;
}

fn main() {
    let outside = selected as u8;
    {
        use values::selected;
        println!("{} {}", outside, selected);
    }
    {
        use values::*;
        println!("{}", selected);
    }
    {
        use values::*;
        use Choice::Hit as selected;
        println!("{}", selected as u8);
    }
}
