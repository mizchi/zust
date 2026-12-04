fn main() {
    fn nested() {
        #[rustc_unroll]
        for _ in 0..2 {}
    }
    nested();
}
