trait Apply<A> {
    type Output;
    fn apply(&mut self, arg: A) -> Self::Output;
}

impl<F, A, R> Apply<A> for F where F: FnMut(A) -> R {
    type Output = R;
    fn apply(&mut self, arg: A) -> R { self(arg) }
}

fn visit<F, R>(mut f: F) -> R
where
    F: for<'a> Apply<&'a String, Output = R>,
{
    let item = "local".to_string();
    let result = f.apply(&item);
    drop(item);
    result
}

struct Output<'a>(&'a String);

fn main() {
    let outer = "retained".to_string();
    let out = visit(|_: &String| Output(&outer));
    println!("{}", out.0);
}
