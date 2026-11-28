// std's `impl<I: ExactSizeIterator> ExactSizeIterator for Copied<I>`: a Copied over an iterator that is not one is
// none, though that iterator has a `len` of its own
struct It<'a> {
    xs: &'a [u8],
}

impl<'a> Iterator for It<'a> {
    type Item = &'a u8;
    fn next(&mut self) -> Option<&'a u8> {
        let (f, r) = self.xs.split_first()?;
        self.xs = r;
        Some(f)
    }
}

impl<'a> It<'a> {
    fn len(&self) -> usize {
        42
    }
}

fn exact<I: ExactSizeIterator>(i: I) -> usize {
    i.len()
}

fn main() {
    let xs = [1u8, 2, 3];
    println!("{}", It { xs: &xs }.len());
    println!("{}", exact(xs.iter().copied()));
    println!("{}", exact(It { xs: &xs }.copied()));
}
