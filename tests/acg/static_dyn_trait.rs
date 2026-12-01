trait ReadValue: Sync {
    fn value(&self) -> u32;
}

struct Nop;
struct Counter(u32);
struct Sum<T>(T);

impl ReadValue for Nop {
    fn value(&self) -> u32 { 0 }
}

impl ReadValue for Counter {
    fn value(&self) -> u32 { self.0 }
}

impl<T: ReadValue> ReadValue for Sum<T> {
    fn value(&self) -> u32 { self.0.value() + EXTRA.value() }
}

static EXTRA: &dyn ReadValue = &Counter(5);
static COUNTER: Counter = Counter(17);
static mut CURRENT: &dyn ReadValue = &Nop;
static VALUES: [&dyn ReadValue; 2] = [&(COUNTER), &Sum(Counter(18))];

fn plus_one(n: u32) -> u32 { n + 1 }
static ITEM: &(dyn Fn(u32) -> u32 + Sync) = &plus_one;
static F: &(dyn Fn(u32) -> u32 + Sync) = &(plus_one as fn(u32) -> u32);

fn main() {
    unsafe {
        let first = CURRENT;
        println!("{}", first.value());
        CURRENT = VALUES[0];
        let second = CURRENT;
        println!("{}", second.value());
    }
    let addr = VALUES[0] as *const dyn ReadValue as *const ();
    assert!(addr == &COUNTER as *const Counter as *const ());
    assert_eq!(std::mem::size_of_val(ITEM), 0);
    assert_eq!(std::mem::align_of_val(ITEM), 1);
    assert_eq!(std::mem::size_of_val(F), std::mem::size_of::<fn(u32) -> u32>());
    assert_eq!(ITEM(41), F(41));
    println!("{} {}", VALUES[1].value(), F(41));
}
