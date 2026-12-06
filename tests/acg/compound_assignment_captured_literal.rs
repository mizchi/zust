use core::ops::AddAssign;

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

fn with_text<F: FnMut(&str) -> Result<(), core::convert::Infallible>>(f: &mut F) {
    f("abc").unwrap();
}

fn main() {
    let mut n = Len(5);
    with_text(&mut |s| {
        n += 1;
        n += s.len();
        Ok(())
    });
    n += Len(4);
    println!("{}", n.0);
}
