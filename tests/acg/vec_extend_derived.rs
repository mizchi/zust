#[derive(Clone)]
struct Label(String);

struct Specialized<T>(u8, *const T);
impl Copy for Specialized<u8> {}
impl<T> Clone for Specialized<T> {
    fn clone(&self) -> Self { Specialized(self.0 + 1, self.1) }
}

struct Conditional<T>(u8, *const T);
impl<T: Copy> Copy for Conditional<T> {}
impl<T> Clone for Conditional<T> {
    fn clone(&self) -> Self { Conditional(self.0 + 1, self.1) }
}

fn __exr_is_copy<T>() -> bool {
    println!("user function");
    false
}

fn main() {
    let src = [Label(String::from("entry"))];
    let mut labels = Vec::new();
    labels.extend_from_slice(&src);
    println!("{} {}", src[0].0, labels[0].0);
    let mut specialized = Vec::new();
    specialized.extend_from_slice(&[Specialized(3, core::ptr::null::<u16>())]);
    let mut copied = Vec::new();
    copied.extend_from_slice(&[Specialized(5, core::ptr::null::<u8>())]);
    let mut conditional = Vec::new();
    conditional.extend_from_slice(&[Conditional(7, core::ptr::null::<String>())]);
    let mut bounded = Vec::new();
    bounded.extend_from_slice(&[Conditional(9, core::ptr::null::<u8>())]);
    println!("{} {} {} {}", specialized[0].0, copied[0].0, conditional[0].0, bounded[0].0);
    if __exr_is_copy::<u8>() { println!("wrong branch"); }
}
