use std::mem::ManuallyDrop;

trait Apply {
    type Value;
    fn apply(&self, value: Self::Value) -> usize;
}

struct Raw(usize);
impl Apply for Raw {
    type Value = String;

    fn apply(&self, value: String) -> usize {
        self.0 + value.len()
    }
}

struct Lock<R> {
    raw: R,
}
struct Guard<'a, R: Apply> {
    lock: &'a Lock<R>,
    value: ManuallyDrop<R::Value>,
}

fn consume<R: Apply>(g: Guard<'_, R>) -> usize {
    let mut g = ManuallyDrop::new(g);
    g.lock
        .raw
        .apply(unsafe { ManuallyDrop::take(&mut g.value) })
}

fn main() {
    let lock = Lock { raw: Raw(3) };
    println!(
        "{}",
        consume(Guard {
            lock: &lock,
            value: ManuallyDrop::new(String::from("abcd"))
        })
    );
}
