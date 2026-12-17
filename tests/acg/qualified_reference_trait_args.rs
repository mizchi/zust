trait Raise<R> {
    fn raise(self, amount: R) -> u32;
}

impl Raise<u8> for &u32 {
    fn raise(self, amount: u8) -> u32 { *self + u32::from(amount) }
}

impl Raise<u32> for &u32 {
    fn raise(self, amount: u32) -> u32 { *self + amount + 2000 }
}

impl Raise<u16> for &u32 {
    fn raise(self, amount: u16) -> u32 { *self + u32::from(amount) + 1000 }
}

impl Raise<u8> for &mut u32 {
    fn raise(self, amount: u8) -> u32 { *self + u32::from(amount) }
}

impl Raise<u16> for &mut u32 {
    fn raise(self, amount: u16) -> u32 { *self + u32::from(amount) + 3000 }
}

impl Raise<u8> for &&u32 {
    fn raise(self, amount: u8) -> u32 { **self + u32::from(amount) }
}

impl Raise<u16> for &&u32 {
    fn raise(self, amount: u16) -> u32 { **self + u32::from(amount) + 6000 }
}

struct Value(u32);

impl Raise<u8> for &Value {
    fn raise(self, amount: u8) -> u32 { self.0 + u32::from(amount) }
}

impl Raise<u16> for &Value {
    fn raise(self, amount: u16) -> u32 { self.0 + u32::from(amount) + 4000 }
}

impl Raise<u8> for &[u8] {
    fn raise(self, amount: u8) -> u32 { self.len() as u32 + u32::from(amount) }
}

impl Raise<u16> for &[u8] {
    fn raise(self, amount: u16) -> u32 { self.len() as u32 + u32::from(amount) + 5000 }
}

fn with_lifetime<'a>(x: &'a u32) -> u32 {
    <&'a u32 as Raise<u16>>::raise(x, 3u16)
}

fn main() {
    let mut x = 5u32;
    println!("{}", <&u32 as Raise<u16>>::raise(&x, 3u16));
    println!("{}", Raise::<u16>::raise(&x, 3u16));
    println!("{}", <&u32 as Raise<u8>>::raise(&x, 3u8));
    println!("{}", with_lifetime(&x));
    println!("{}", <&mut u32 as Raise<u16>>::raise(&mut x, 3u16));
    println!("{}", <&Value as Raise<u16>>::raise(&Value(x), 3u16));
    println!("{}", <&[u8] as Raise<u16>>::raise(&[1u8, 2][..], 3u16));
    println!("{}", <&&u32 as Raise<u16>>::raise(&&x, 3u16));
}
