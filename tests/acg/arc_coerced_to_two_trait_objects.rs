use std::fmt::{Debug, Display};
use std::rc::Rc;
use std::sync::Arc;

trait Shape {
    fn area(&self) -> u32;
}
trait Named {
    fn name(&self) -> &'static str;
}
struct Square(u32);
impl Shape for Square {
    fn area(&self) -> u32 {
        self.0 * self.0
    }
}
impl Named for Square {
    fn name(&self) -> &'static str {
        "square"
    }
}

trait Count {
    fn count(&self) -> (usize, Option<Square>);
}
impl Count for Square {
    fn count(&self) -> (usize, Option<Square>) {
        (self.0 as usize, Some(Square(self.0 + 1)))
    }
}

struct Views {
    shape: Arc<dyn Shape>,
    named: Arc<dyn Named>,
}

fn views(value: Square) -> Views {
    let inst = Arc::new(value);
    Views { shape: inst.clone(), named: inst }
}

fn main() {
    let v = views(Square(3));
    println!("{} {} {}", v.shape.area(), v.named.name(), Arc::strong_count(&v.shape));

    let inst = Arc::new(5i32);
    let a: Arc<dyn Debug> = inst.clone();
    let b: Arc<dyn Display> = inst;
    println!("{:?} {}", a, b);

    let lit = Arc::new(7);
    let c: Arc<dyn Debug> = lit.clone();
    let x: i32 = *lit;
    println!("{:?} {}", c, x);

    // (an object's method through the Arc, its result read before a guard settles the literal)
    let counter: Arc<dyn Count> = Arc::new(Square(4));
    match (counter.count(), 1u8) {
        ((n, Some(next)), _) if n > 0 => {
            let kept: Square = next;
            println!("{} {}", n, kept.area());
        }
        _ => {}
    }

    let rc = Rc::new(Square(2));
    let d: Rc<dyn Shape> = rc.clone();
    let e: Rc<dyn Named> = rc;
    println!("{} {} {}", d.area(), e.name(), Rc::strong_count(&d));
}
