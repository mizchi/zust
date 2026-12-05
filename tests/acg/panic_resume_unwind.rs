// `resume_unwind` gives `!`: a match arm, a fn's tail, a closure's result.
use std::any::Any;
use std::panic::{self, resume_unwind, AssertUnwindSafe};

fn run<T>(f: impl FnOnce() -> T) -> T {
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(payload) => panic::resume_unwind(payload),
    }
}

fn pass(r: Result<u32, Box<dyn Any + Send>>) -> u32 {
    r.unwrap_or_else(|p| resume_unwind(p))
}

fn never(p: Box<dyn Any + Send>) -> ! {
    std::panic::resume_unwind(p)
}

fn main() {
    println!("{}", run(|| 5u32));
    println!("{}", run(|| String::from("s")));
    println!("{}", pass(Ok(8)));
    let r: Result<u8, Box<dyn Any + Send>> = Ok(1);
    let v = match r {
        Ok(v) => v,
        Err(p) => never(p),
    };
    println!("{v}");
}
