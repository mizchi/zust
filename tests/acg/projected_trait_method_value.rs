trait Mask {
    fn offset(self) -> usize;
}

trait Equality {
    type Mask: Mask;
}

trait Vector {
    type Equality: Equality;
}

fn offset<V: Vector>(mask: <<V as Vector>::Equality as Equality>::Mask) -> usize {
    let to_offset = <<V as Vector>::Equality as Equality>::Mask::offset;
    to_offset(mask)
}

struct Test;
struct Digit(u8);

impl Digit {
    fn offset(self) -> usize {
        100
    }
}

impl Mask for Digit {
    fn offset(self) -> usize {
        self.0 as usize + 3
    }
}

impl Equality for Test {
    type Mask = Digit;
}

impl Vector for Test {
    type Equality = Test;
}

fn main() {
    let concrete = <Test as Equality>::Mask::offset;
    println!("{} {}", offset::<Test>(Digit(4)), concrete(Digit(4)));
}
