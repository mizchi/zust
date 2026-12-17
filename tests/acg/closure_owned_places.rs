struct Owned(String);
impl Owned {
    fn eat(self) -> usize {
        self.0.len()
    }
}

struct Pair {
    first: String,
    second: String,
}

struct DropLog(&'static str);
impl DropLog {
    fn eat(self) {}
}
impl Drop for DropLog {
    fn drop(&mut self) {
        println!("{}", self.0);
    }
}

fn run<R>(f: impl FnOnce() -> R) -> R {
    f()
}

fn eat(s: String) -> usize {
    s.len()
}

fn eat_array(values: [String; 1]) -> usize {
    values[0].len()
}

fn main() {
    let t = (Owned("ab".into()), 1u8);
    println!("{}", run(|| t.0.eat()));

    let boxed = Box::new(String::from("zz"));
    println!("{}", run(|| eat(*boxed)));

    let boxed_array = Box::new([String::from("array")]);
    println!("{}", run(|| eat_array(*boxed_array)));

    let pair = Pair { first: "abc".into(), second: "d".into() };
    println!("{}", run(|| pair.first.into_bytes().len()));
    println!("{}", pair.second);

    let borrowed = || pair.second.len();
    println!("{} {}", borrowed(), borrowed());
    drop(pair.second);

    let copied = Box::new(7u32);
    let read = || *copied;
    println!("{} {} {}", read(), read(), *copied);

    let pair = (DropLog("first"), DropLog("second"));
    let consume = || pair.0.eat();
    let boxed = Box::new(DropLog("boxed"));
    let consume_box = || drop(*boxed);
    println!("before");
    consume();
    consume_box();
    println!("after");
    drop(pair.1);
}
