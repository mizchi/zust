use core::ops::{Add, AddAssign};

#[derive(Clone, Copy)]
struct Len(usize);

impl AddAssign for Len {
    fn add_assign(&mut self, n: Self) {
        self.0 += n.0;
    }
}

impl AddAssign<usize> for Len {
    fn add_assign(&mut self, n: usize) {
        self.0 += n;
    }
}

impl Add for Len {
    type Output = Len;
    fn add(self, rhs: Len) -> Len { Len(self.0 + rhs.0) }
}

impl Add<usize> for Len {
    type Output = Len;
    fn add(self, rhs: usize) -> Len { Len(self.0 + rhs) }
}

impl Add<i32> for Len {
    type Output = Len;
    fn add(self, rhs: i32) -> Len { Len(self.0 + rhs as usize + 100) }
}

trait Length { fn hint(&self) -> Len; }
impl Length for &str { fn hint(&self) -> Len { Len(self.len()) } }

fn with_text<F: FnMut(&str) -> Result<(), core::convert::Infallible>>(f: &mut F) {
    f("abc").unwrap();
}

fn main() {
    let mut n = Len(5);
    with_text(&mut |s| {
        n += 1;
        n += Length::hint(&s) + 1;
        Ok(())
    });
    n += Len(4);
    println!("{}", n.0);
}
