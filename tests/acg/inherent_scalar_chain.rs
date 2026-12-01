struct N(i64);

impl N {
    fn abs(self) -> N { N(self.0.abs()) }
}

fn main() {
    let n = N(-3)
        .abs().abs().abs().abs().abs().abs()
        .abs().abs().abs().abs().abs().abs()
        .abs().abs().abs().abs().abs().abs()
        .abs().abs().abs().abs().abs().abs();
    println!("{}", n.0);
}
