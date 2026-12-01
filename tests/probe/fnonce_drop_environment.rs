struct Guard(&'static str);
impl Drop for Guard {
    fn drop(&mut self) { println!("drop {}", self.0); }
}

fn once<F: FnOnce()>(f: F) {
    f();
    println!("generic after");
}

fn factory() -> impl FnOnce() {
    let g: Guard = Guard("opaque");
    move || { let _ = &g; println!("factory"); }
}

fn argument_returns(early: bool) {
    let g = Guard("argument");
    let text = String::from("x");
    let call = move |_: u8| { let _ = &g; drop(text); println!("argument"); };
    call(if early { return } else { 0 });
    println!("argument after");
}

fn main() {
    let g = Guard("guard");
    let text = String::from("x");
    let f = move || { let _ = &g; drop(text); println!("in call"); };
    f();
    println!("after call");

    let pair = (Guard("partial"), String::from("two"));
    let f = move || { let _ = &pair; println!("{}", pair.1.into_bytes().len()); };
    f();
    println!("partial after");

    let g = Guard("generic");
    once(move || { let _ = &g; println!("generic"); });
    let f = factory();
    f();
    println!("factory after");

    let f = factory();
    let outer = move || { f(); println!("outer after inner"); };
    outer();
    println!("outer after call");

    let f = factory();
    let implicit = || { f(); println!("implicit after inner"); };
    implicit();

    let g = Guard("repeat");
    let mut count = 0;
    let mut repeat = move || { let _ = &g; count += 1; println!("{}", count); };
    repeat();
    repeat();
    argument_returns(true);
    argument_returns(false);
    println!("end");
}
