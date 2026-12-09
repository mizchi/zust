// `Vec::from(Box<[T]>)` and `Box<[T]>::into()` move the boxed slice's own items (axum-core's `Vec::from(self)`)
struct Loud(&'static str);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn main() {
    let b: Box<[u8]> = vec![1u8, 2].into_boxed_slice();
    let v = Vec::from(b);
    println!("{:?}", v);
    let b2: Box<[String]> = vec!["a".to_string(), "bb".to_string()].into_boxed_slice();
    let mut v2: Vec<String> = b2.into();
    v2.push("ccc".to_string());
    println!("{:?}", v2);
    let b3: Box<[Loud]> = vec![Loud("x"), Loud("y")].into_boxed_slice();
    let mut v3 = Vec::from(b3);
    let y = v3.pop();
    println!("len {}", v3.len());
    drop(v3);
    println!("popped {}", y.as_ref().map_or("", |l| l.0));
}
