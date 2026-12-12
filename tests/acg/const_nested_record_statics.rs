#[derive(Copy, Clone)]
struct Inner { value: i64 }
#[derive(Copy, Clone)]
struct Outer { inner: Inner }
impl Outer {
    const fn new(n: i64) -> Self {
        let mut value = n;
        if value < 0 {
            value += 2;
        }
        Self { inner: Inner { value } }
    }
    const fn get(self) -> i64 {
        self.inner.value
    }
}
static RECORD: Outer = Outer::new(-8);
static VALUE: i64 = Outer::new(-5).get();
fn main() { println!("{} {VALUE}", RECORD.inner.value); }
