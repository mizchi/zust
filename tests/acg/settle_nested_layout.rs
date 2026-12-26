// Force W<N14> to be instantiated before its argument has a size.
struct Pre(*const W<N14>);
struct N0(W<N1>);
struct N1(W<N2>);
struct N2(W<N3>);
struct N3(W<N4>);
struct N4(W<N5>);
struct N5(W<N6>);
struct N6(W<N7>);
struct N7(W<N8>);
struct N8(W<N9>);
struct N9(W<N10>);
struct N10(W<N11>);
struct N11(W<N12>);
struct N12(W<N13>);
struct N13(W<N14>);
struct W<T>(T);
struct N14([u64; 8]);
fn main() {
    println!(
        "{} {} {}",
        std::mem::size_of::<N0>(),
        std::mem::size_of::<N8>(),
        std::mem::size_of::<N14>()
    );
}
