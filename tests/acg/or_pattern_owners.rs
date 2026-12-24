#![allow(unused_variables, unused_assignments, unused_parens)]

struct Mark(u8);

impl Drop for Mark {
    fn drop(&mut self) {
        println!("{}", self.0);
    }
}

fn take(_a: Mark, (Ok(b) | Err(b)): Result<Mark, Mark>, _c: Mark) {}

fn main() {
    take(Mark(1), Err(Mark(2)), Mark(3));
    {
        let ((true, a, b) | (false, b, a));
        b = Mark(4);
        a = Mark(5);
    }
    let (Ok(v) | Err(v));
    v = Mark(6);
    match [Mark(7), Mark(8)] {
        [m | m, _] | [_, m | m] if m.0 > 0 => println!("bound {}", m.0),
        _ => unreachable!(),
    };
}
