// `mem::transmute` named as a value with no fn pointer type asked for: the fn item, called through its binding (#432's review)
fn main() {
    let f = std::mem::transmute::<u32, f32>;
    println!("{}", unsafe { f(0x3f800000) });
}
