use std::array;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPPED: AtomicUsize = AtomicUsize::new(0);

struct Token;

impl Drop for Token {
    fn drop(&mut self) {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

fn main() {
    let mut remaining: array::IntoIter<Token, 3> = [Token, Token, Token].into_iter();
    let first = remaining.next().unwrap();
    let last = remaining.next_back().unwrap();
    drop(remaining);
    println!("{}", DROPPED.load(Ordering::Relaxed));
    drop(first);
    drop(last);
    let empty: array::IntoIter<Token, 0> = [].into_iter();
    drop(empty);
    println!("{}", DROPPED.load(Ordering::Relaxed));
}
