trait ReplaceEnds {
    fn replace_ends(&mut self);
}

impl ReplaceEnds for [u8] {
    fn replace_ends(&mut self) {
        self[0] = 7;
    }
}

impl ReplaceEnds for Box<[u8]> {
    fn replace_ends(&mut self) {
        self[0] = 23;
    }
}

trait ReplaceLast {
    fn replace_last(&mut self);
}

impl ReplaceLast for [u8] {
    fn replace_last(&mut self) {
        self[1] = 61;
    }
}

struct Owned(Box<[u8]>);

impl Drop for Owned {
    fn drop(&mut self) {
        self.0.replace_ends();
        let borrowed = &mut self.0;
        borrowed.replace_last();
        println!("{} {}", self.0[0], self.0[1]);
    }
}

trait Mark {}

trait ReplaceFirst {
    fn replace_first(&mut self);
}

impl<T: Mark> ReplaceFirst for Box<[T]> {
    fn replace_first(&mut self) {}
}

impl ReplaceFirst for [u8] {
    fn replace_first(&mut self) {
        self[0] = 3;
    }
}

fn main() {
    let _owned = Owned(vec![0u8, 1].into_boxed_slice());
    let mut slice = vec![0u8].into_boxed_slice();
    slice.replace_first();
    println!("{}", slice[0]);
}
