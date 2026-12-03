#[derive(Clone)]
struct Label(String);

fn __exr_is_copy<T>() -> bool {
    println!("user function");
    false
}

fn main() {
    let src = [Label(String::from("entry"))];
    let mut labels = Vec::new();
    labels.extend_from_slice(&src);
    println!("{} {}", src[0].0, labels[0].0);
    if __exr_is_copy::<u8>() { println!("wrong branch"); }
}
