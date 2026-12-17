// Type parameters that only another parameter's Fn bound names, solved from the closure the outer closure returns
struct State {
    seen: u32,
}

fn bind<T, U, A, B, F>(mut a: A, mut f: F) -> impl FnMut(&mut State) -> Result<U, ()>
where
    F: FnMut(T) -> B,
    A: FnMut(&mut State) -> Result<T, ()>,
    B: FnMut(&mut State) -> Result<U, ()>,
{
    move |state| {
        let r = a(state)?;
        f(r)(state)
    }
}

fn atom<T>(x: T) -> impl FnMut(&mut State) -> Result<T, ()> {
    let mut x = Some(x);
    move |s| {
        s.seen += 1;
        x.take().map_or(Err(()), Ok)
    }
}

fn mk<U, B: FnMut(i32) -> Option<U>, F: FnMut(u8) -> B>(mut f: F) -> Option<U> {
    f(1)(2)
}

fn run<U, B: FnOnce() -> U, F: FnOnce() -> B>(f: F) -> U {
    f()()
}

fn run3<U, H: Fn() -> U, G: Fn() -> H, F: Fn() -> G>(f: F) -> U {
    f()()()
}

fn pair<U, V, B: Fn(u8) -> (U, V), F: Fn() -> B>(f: F) -> (U, V) {
    f()(7)
}

fn ap<U, B: Fn(U) -> U, F: Fn() -> B>(f: F, u: U) -> U {
    f()(u)
}

fn main() {
    let mut st = State { seen: 0 };
    let r = bind(atom(5), |x| atom(x > 4))(&mut st);
    println!("{:?} {}", r, st.seen);
    let mut again = bind(atom(1u8), |x| atom(x as u32 * 10));
    println!("{:?} {:?} {}", again(&mut st), again(&mut st), st.seen);
    println!("{:?}", mk(|x| move |y: i32| Some(x as i32 * 10 + y)));
    println!("{:?}", mk(|x| move |_| Some(x > 4)));
    let z = run(|| || 5u8);
    println!("{}", z + 1);
    println!("{}", run(|| || vec![1u8, 2, 3]).len());
    let s = String::from("ab");
    println!("{}", run3(move || { let s = s.clone(); move || { let s = s.clone(); move || s.clone() + "c" } }));
    println!("{:?}", pair(|| |x| (x, x > 5)));
    println!("{}", ap(|| |x: u16| x * 3, 7));
}
