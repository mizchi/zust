struct Entry(u8);

impl Entry {
    fn keep<'a, F: FnMut(&str) -> bool>(&self, predicate: &'a mut F) -> &'a mut F {
        predicate
    }
}

fn invalid<F: FnMut(&str) -> bool + 'static>(entries: &[Entry], mut predicate: F) -> Vec<&'static mut F> {
    entries.iter().map(|entry| entry.keep(&mut predicate)).collect()
}

fn main() {
    let _ = invalid(&[Entry(1)], |_: &str| true);
}
