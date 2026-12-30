// `copied` and `cloned` of a loop's iterator, one after another: each reads what the reference it gets points to
struct D(u8);

impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

impl Clone for D {
    fn clone(&self) -> D {
        println!("clone {}", self.0);
        D(self.0 + 10)
    }
}

fn owned<T: Clone>(items: &[&T]) -> Vec<T> {
    let mut out = Vec::new();
    for x in items.iter().copied().cloned() {
        out.push(x);
    }
    out
}

fn main() {
    let (a, b) = (D(1), D(2));
    for x in [&a, &b].iter().copied().cloned() {
        println!("got {}", x.0);
        if x.0 == 11 {
            continue;
        }
        break;
    }
    let s = String::from("text");
    let r = &s;
    for x in [&r].iter().copied().copied().cloned() {
        println!("{x}");
    }
    for (i, x) in [&r, &r].iter().cloned().cloned().cloned().enumerate() {
        println!("{i} {x}");
    }
    let n = 7u8;
    let p = &n;
    for x in vec![&p, &p].iter().copied().copied().copied().rev() {
        println!("{}", x + 1);
    }
    println!("{:?} {}", owned(&[&s, &String::from("more")]), owned(&[&a]).len());
}
