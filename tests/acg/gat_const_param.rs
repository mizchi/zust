pub trait RotatorSelect {
    type Rotator<const COUNT: u32>: Default;
}
pub struct SelectNormal;
pub struct SelectBiased;
impl RotatorSelect for SelectNormal {
    type Rotator<const COUNT: u32> = Rotator<COUNT>;
}
impl RotatorSelect for SelectBiased {
    type Rotator<const COUNT: u32> = BiasedRotator;
}
#[derive(Default, Debug)]
pub struct Rotator<const COUNT: u32> {
    next: u32,
}
impl<const COUNT: u32> Rotator<COUNT> {
    pub fn num_skip(&mut self) -> u32 {
        let num_skip = self.next;
        self.next += 1;
        if self.next == COUNT {
            self.next = 0;
        }
        num_skip
    }
}
#[derive(Default, Debug)]
pub struct BiasedRotator {}
impl BiasedRotator {
    pub fn num_skip(&mut self) -> u32 {
        0
    }
}
fn main() {
    let mut r = <SelectNormal as RotatorSelect>::Rotator::<{ 1 + 1 + 1 }>::default();
    let mut b = <SelectBiased as RotatorSelect>::Rotator::<{ 1 + 1 + 1 }>::default();
    for _ in 0..5 {
        print!("{} {} ", r.num_skip(), b.num_skip());
    }
    println!("{:?} {:?}", r, b);
}
