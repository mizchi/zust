trait Tool {
    fn n(&self) -> i32;
}
struct Left(i32);
struct Right(i32);
impl Tool for Left {
    fn n(&self) -> i32 {
        self.0
    }
}
impl Tool for Right {
    fn n(&self) -> i32 {
        self.0
    }
}
fn pick(n: i32, flag: bool) -> Box<dyn Tool> {
    let a = || Box::new(Left(n));
    let b = || Box::new(Right(n + 1));
    if n == 0 {
        return a();
    }
    if let Some(val) = Some(flag) {
        let v: Box<dyn Tool> = if val { a() } else { b() };
        return v;
    }
    let v = a();
    v
}
fn main() {
    println!("{} {}", pick(3, true).n(), pick(4, false).n())
}
