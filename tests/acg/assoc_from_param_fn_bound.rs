// An impl whose parameter only the Fn bound of another says, `impl<T: FnOnce() -> R, R> Job for Task<T> { type Output = R; }` (tokio's BlockingTask)
trait Job {
    type Output;
    fn run(&mut self) -> Self::Output;
}
struct Task<T> {
    func: Option<T>,
}
impl<T, R> Job for Task<T>
where
    T: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    type Output = R;
    fn run(&mut self) -> R {
        let f = self.func.take().expect("ran twice");
        f()
    }
}
struct Mapped<F>(F);
impl<F: Fn(u8) -> R, R: Default> Job for Mapped<F> {
    type Output = (R, R);
    fn run(&mut self) -> (R, R) {
        ((self.0)(1), R::default())
    }
}
fn drive<J: Job>(mut j: J) -> J::Output {
    j.run()
}
fn output_len<J: Job<Output = String>>(j: J) -> usize {
    drive(j).len()
}
fn plain() -> u16 {
    7
}
fn main() {
    let s = String::from("blocking");
    let out: String = drive(Task { func: Some(move || s + " task") });
    println!("{out}");
    println!("{}", output_len(Task { func: Some(|| String::from("abc")) }));
    println!("{}", drive(Task { func: Some(Box::new(|| 2.5f32)) }));
    println!("{}", drive(Task { func: Some(plain as fn() -> u16) }));
    println!("{:?}", drive(Mapped(|b: u8| b as i64 + 1)));
    let t: <Task<fn() -> u16> as Job>::Output = 3;
    println!("{t}");
}
