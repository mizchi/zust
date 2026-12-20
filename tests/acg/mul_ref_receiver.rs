use std::ops::Mul;
fn main() {
    let mut xs = vec![2.0f32, 3.0];
    let y = 2.0f32;
    for x in &mut xs {
        *x = x.mul(y);
    }
    println!("{:?}", xs);
}
