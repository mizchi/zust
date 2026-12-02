// Rc / Arc of an unsized value (`Rc<dyn Tr>`, `Arc<str>`, `Rc<[T]>`): the pointer holds the value's address (a fat
// one for these), coercions from `Rc<T>`, `From<&str>` / `From<String>` / `From<Vec<T>>`, range indexing through the
// Deref, `{:?}` of the slice, `Option<Arc<str>>::as_deref`, and the values dropped through their vtables
use std::rc::Rc;
use std::sync::Arc;
trait Shape {
    fn area(&self) -> u32;
}
struct Sq(u32);
impl Shape for Sq {
    fn area(&self) -> u32 {
        self.0 * self.0
    }
}
impl Drop for Sq {
    fn drop(&mut self) {
        println!("drop sq {}", self.0);
    }
}
fn main() {
    let a: Arc<dyn Shape> = Arc::new(Sq(3));
    let b = a.clone();
    println!("{} {}", a.area(), Arc::strong_count(&b));
    let s: Arc<str> = Arc::from("hello");
    let t: Rc<str> = Rc::from(String::from("abc"));
    let u: Arc<[u8]> = Arc::from(vec![1u8, 2, 3]);
    let v: Option<Arc<str>> = Some(s.clone());
    println!("{} {} {:?} {:?} {}", s, t.len(), u, v.as_deref(), &s[1..3]);
    let shapes: Vec<Rc<dyn Shape>> = vec![Rc::new(Sq(1)), Rc::new(Sq(2))];
    println!("{}", shapes.iter().map(|s| s.area()).sum::<u32>());
    let w: Rc<[u8]> = Rc::from(vec![4u8, 5, 6]);
    println!("{:?} {} {}", &w[1..], w[0], w.len());
    let x: Rc<[u8; 3]> = Rc::new([7, 8, 9]);
    let y: Rc<[u8]> = x;
    println!("{:?} {}", y, Rc::strong_count(&y));
    let z: Arc<str> = Arc::from(String::from("tail"));
    let z2 = z.clone();
    println!("{} {} {}", z2, Arc::strong_count(&z), Arc::ptr_eq(&z, &z2));
}
