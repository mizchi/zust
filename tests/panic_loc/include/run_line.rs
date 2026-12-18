include!("consts.rs");

fn main() {
    println!("{} {} {}", A, file!(), line!());
    if A == 1 {
        panic!("boom");
    }
}
