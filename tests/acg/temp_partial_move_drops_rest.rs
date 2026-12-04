struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn pair(a: u32) -> Option<(D, D)> {
    Some((D(a), D(a + 1)))
}
fn tup(a: u32) -> (D, D) {
    (D(a), D(a + 1))
}
struct S { a: D, b: D }
fn st(a: u32) -> Option<S> { Some(S { a: D(a), b: D(a + 1) }) }
fn main() {
    {
        let (_, v) = tup(10);
        println!("1 {}", v.0);
    }
    {
        match pair(20) {
            Some((_, v)) => println!("2 {}", v.0),
            None => {}
        }
    }
    {
        if let Some((_, v)) = pair(30) {
            println!("3 {}", v.0);
        }
    }
    {
        let p = pair(40);
        match p {
            Some((_, v)) => println!("4 {}", v.0),
            None => {}
        }
    }
    {
        let x = match pair(50) {
            Some((_, v)) => Some(v),
            None => None,
        };
        println!("5");
    }
    {
        let x = match pair(60) {
            Some((_, v)) => v,
            None => D(0),
        };
        println!("6");
    }
    {
        let x = match st(70) {
            Some(S { b, .. }) => Some(b),
            None => None,
        };
        println!("7");
    }
    {
        let p = pair(80);
        let x = match p {
            Some((_, v)) => Some(v),
            None => None,
        };
        println!("8");
    }
    {
        let x = if let Some((_, v)) = pair(90) { Some(v) } else { None };
        println!("9");
    }
    {
        let x = match tup(100) {
            (_, v) => Some(v),
        };
        println!("10");
    }
    {
        let (moved, ref borrowed) = tup(110);
        println!("borrowed {}", borrowed.0);
        drop(moved);
        println!("leave ref");
    }
    let _ = (
        if let Some((moved, _)) = pair(120) { drop(moved); } else {},
        println!("after if let"),
    );
}
