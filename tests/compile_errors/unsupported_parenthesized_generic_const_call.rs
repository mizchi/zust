struct S(u8);

impl S {
    const fn make<T>(x: u8) -> Self { S(x + 1) }
}

static X: S = (S::make::<()>)(3);

fn main() {
    println!("{}", X.0);
}
