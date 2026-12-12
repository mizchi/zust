trait Check<const VALUE: bool> {
    fn run() {}
}

impl Check<false> for () {}
impl Check<true> for () {}

fn run<const VALUE: bool>() {
    <() as Check<VALUE>>::run();
}

fn main() {
    run::<false>();
}
