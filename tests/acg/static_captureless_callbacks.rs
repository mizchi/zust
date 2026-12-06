struct Callbacks {
    plus_one: fn(u8) -> u8,
    plus_two: fn(u8) -> u8,
}

static CALLBACKS: Callbacks = Callbacks {
    plus_one: |input| input + 1,
    plus_two: |input| input + 2,
};

struct Lazy<T, F = fn() -> T> {
    initialize: F,
    value: Option<T>,
}

impl<T, F> Lazy<T, F> {
    const fn new(initialize: F) -> Self {
        Self { initialize, value: None }
    }
}

static BASE: u8 = 31;
static LAZY: Lazy<u8> = Lazy::new(|| BASE);

fn main() {
    println!("{} {} {:?} {}", (CALLBACKS.plus_one)(40), (CALLBACKS.plus_two)(50), LAZY.value, (LAZY.initialize)());
}
