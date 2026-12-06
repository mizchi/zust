trait Right { const VALUE: Self; }
trait Wrong { const VALUE: Self; }
impl Right for &[u32] { const VALUE: Self = &[]; }

fn main() {
    let _ = <&[u32] as Wrong>::VALUE;
}
