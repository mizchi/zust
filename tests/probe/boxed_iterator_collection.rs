use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPS: AtomicUsize = AtomicUsize::new(0);

struct Value(u8);

impl Drop for Value {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }
}

fn main() {
    let values: Box<[u8]> = (1..4).collect();
    let inferred = [11u16, 12].iter().copied().collect::<Box<[_]>>();
    let empty = std::iter::empty::<u32>().collect::<Box<[_]>>();
    assert_eq!(&*values, &[1, 2, 3]);
    assert_eq!(&*inferred, &[11, 12]);
    assert_eq!(empty.len(), 0);

    let chars: Box<str> = ['a', 'é'].iter().collect();
    let words: Box<str> = ["caf", "é"].iter().copied().collect();
    let boxed: Box<str> = std::iter::once(String::from("box").into_boxed_str()).collect();
    let cow: Box<str> = std::iter::once(Cow::Borrowed("cow")).collect();
    assert_eq!(&*chars, "aé");
    assert_eq!(&*words, "café");
    assert_eq!(&*boxed, "box");
    assert_eq!(&*cow, "cow");

    let tracked: Box<[Value]> = (0u8..3).map(Value).collect();
    assert_eq!(tracked[2].0, 2);
    drop(tracked);
    assert_eq!(DROPS.load(Ordering::SeqCst), 3);
}
