trait Pow<Rhs> {
    type Output;
    fn pow(self, rhs: Rhs) -> Self::Output;
}

struct C<T>(T);

impl<'a, T> Pow<u8> for &'a C<T> {
    type Output = u32;
    fn pow(self, exp: u8) -> u32 {
        exp as u32
    }
}

impl<'a, T> Pow<u16> for &'a C<T> {
    type Output = u32;
    fn pow(self, exp: u16) -> u32 {
        exp as u32 + 1000
    }
}

impl<T: Clone> Pow<f32> for C<T> {
    type Output = u32;
    fn pow(self, _exp: f32) -> u32 {
        9
    }
}

fn main() {
    let c = C(0u64);
    println!("{}", (&c).pow(3u16));
    println!("{}", (&c).pow(3u8));
    println!("{}", Pow::pow(&c, 3u16));
    struct N;
    println!("{}", (&C(N)).pow(3u16));
}
