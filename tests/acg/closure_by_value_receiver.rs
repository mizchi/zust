// A closure written without `move` that calls a method taking `self` by value on a captured value holds the value
// by value: a method of the type's own impl (also of a Box's value), a trait's default method, a blanket impl's, an
// iterator's adapter.
// (It held a pointer and the value was dropped twice.)
struct Task(String);
impl Task {
    fn run(self) -> usize {
        self.0.len()
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
struct Plain(Vec<u8>);
impl Plain {
    fn finish(self) -> Vec<u8> {
        self.0
    }
}
fn budget<R>(f: impl FnOnce() -> R) -> R {
    f()
}
trait Finish: Sized {
    fn label(&self) -> String;
    fn finish(self) -> String {
        format!("done {}", self.label())
    }
}
struct A(String);
impl Finish for A {
    fn label(&self) -> String {
        self.0.clone()
    }
}
trait Take {
    fn take_it(self) -> usize;
}
impl<T: AsRef<str>> Take for T {
    fn take_it(self) -> usize {
        self.as_ref().len()
    }
}
fn main() {
    let s = String::from("abc");
    let f = || s.into_bytes();
    println!("{:?}", f());
    let o = Some(String::from("x"));
    println!("{}", budget(|| o.unwrap()));
    let p = Plain(vec![1, 2]);
    println!("{:?}", budget(|| p.finish()));
    let task = Task("t1".to_string());
    let n = budget(|| {
        let n = task.run();
        println!("ran");
        n
    });
    println!("{n}");
    let task = Task("t2".to_string());
    let tasks = vec![Task("t3".to_string())];
    let n = budget(|| {
        task.run();
        let mut k = 0;
        for task in tasks {
            k += task.run();
        }
        k
    });
    println!("{n}");
    let a = A("x".to_string());
    println!("{}", budget(|| a.finish()));
    let s = String::from("hello");
    println!("{}", budget(|| s.take_it()));
    let it = vec![String::from("q")].into_iter();
    println!("{:?}", budget(|| it.collect::<Vec<_>>()));
    let v = vec![String::from("a"), String::from("bb")];
    println!("{}", budget(|| v.into_iter().map(|s| s.len()).sum::<usize>()));
    let o: Option<Vec<u8>> = Some(vec![1]);
    println!("{:?}", budget(|| o.unwrap_or_default()));
    let r: Result<String, String> = Ok("r".to_string());
    println!("{:?}", budget(|| r.ok()));
    // (through a Box: the method is the value's, and the call moves out of the box)
    let boxed = Box::new(Task("t4".to_string()));
    println!("{}", budget(|| boxed.run()));
    let boxed = Box::new(Plain(vec![7]));
    let f = || boxed.finish();
    println!("{:?}", f());
    println!("end");
}
