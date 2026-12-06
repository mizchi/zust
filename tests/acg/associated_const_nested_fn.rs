struct Callback {
    call: fn(u32) -> u32,
}

fn call(x: u32) -> u32 {
    x + 100
}

impl Callback {
    const FIRST: Self = {
        fn call(x: u32) -> u32 { x + 1 }
        Self { call }
    };

    const SECOND: Self = {
        fn call(x: u32) -> u32 { x + 2 }
        Self { call }
    };
}

fn main() {
    println!("{} {} {}", (Callback::FIRST.call)(10), (Callback::SECOND.call)(10), call(10));
}
