// `Box::<dyn Any>::downcast::<T>(b)`, the inherent method named by its path.

use std::any::Any;

fn message(payload: Box<dyn Any>) -> String {
    let payload = match Box::<dyn Any + 'static>::downcast::<String>(payload) {
        Ok(s) => return *s,
        Err(e) => e,
    };
    match Box::<dyn Any>::downcast::<&str>(payload) {
        Ok(s) => s.to_string(),
        Err(p) => format!("? {}", p.is::<i32>()),
    }
}

fn main() {
    println!("{}", message(Box::new(String::from("a"))));
    println!("{}", message(Box::new("b")));
    println!("{}", message(Box::new(3i32)));
}
