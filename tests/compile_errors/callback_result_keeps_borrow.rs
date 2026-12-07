fn run<F, R>(mut f: F) -> Option<R>
where
    F: FnMut(&u8) -> Option<R>,
{
    f(&0)
}

fn invalid<'a>(_: &'a u8) -> Option<&'a u8> {
    let value = 7;
    let result = run(|_| Some(&value));
    result
}

fn main() {
    println!("{:?}", invalid(&1));
}
