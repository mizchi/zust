// A `Box<F>` of a closure is each Fn trait the closure is (std's impls for Box), also through a second Box and a `&mut`
fn run<F: FnOnce() -> R, R>(f: F) -> R {
    f()
}
fn run_mut<F: FnMut(i32) -> i32>(mut f: F) -> i32 {
    f(1) + f(2)
}
fn run_ref<F: Fn(&str) -> usize>(f: F) -> usize {
    f("abc") + f("de")
}
fn boxed<F: FnOnce() -> R, R>(f: F) -> R {
    // (std: `impl<A, F: FnOnce<A>> FnOnce<A> for Box<F>`)
    run(Box::new(f))
}
struct Loud(&'static str);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn main() {
    let s = String::from("moved");
    println!("{}", boxed(move || s + "!"));
    let l = Loud("captured");
    println!("{}", boxed(move || { let l = l; l.0.len() }));
    let b = Box::new(|| 5);
    println!("{}", b());
    let mut total = 0;
    println!("{}", run_mut(Box::new(|x: i32| { total += x; total })));
    println!("{}", run_ref(Box::new(|s: &str| s.len())));
    let never = Box::new({ let l = Loud("never called"); move || l.0.len() });
    drop(never);
    // (a Box of a Box, a boxed fn item, and a boxed closure kept and called twice through `&mut`)
    println!("{}", run(Box::new(Box::new(|| String::from("twice boxed")))));
    fn nine() -> i32 { 9 }
    println!("{}", run(Box::new(nine)));
    let mut count = vec![0u8];
    let mut bump = Box::new(|x: i32| { count.push(x as u8); count.len() as i32 });
    println!("{} {}", run_mut(&mut bump), run_mut(&mut *bump));
    let words = vec![String::from("a"), String::from("bb")];
    println!("{}", run(Box::new(move || words.into_iter().map(|w| w.len()).sum::<usize>())));
    println!("end");
}
