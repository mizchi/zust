fn budget<R>(f: impl FnOnce() -> R) -> R {
    f()
}

struct Context<'a>(&'a str);

trait Step {
    type Output;

    fn step(&mut self, context: &mut Context<'_>) -> Option<Self::Output>;
}

struct Counter(u32);

impl Step for Counter {
    type Output = &'static str;

    fn step(&mut self, context: &mut Context<'_>) -> Option<&'static str> {
        assert_eq!(context.0, "context");
        if self.0 == 0 {
            Some("done")
        } else {
            self.0 -= 1;
            None
        }
    }
}

fn block_on<F: Step>(mut future: F) -> F::Output {
    let name = String::from("context");
    let mut context = Context(&name);
    loop {
        if let Some(value) = budget(|| future.step(&mut context)) {
            return value;
        }
    }
}

fn main() {
    println!("{}", block_on(Counter(2)));
}
