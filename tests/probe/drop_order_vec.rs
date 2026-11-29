// A Vec drops its elements first to last, in index order, as std's `drop_in_place` of the slice: at the end of its
// scope, by `drop`, on an assignment, by truncate / clear / resize / the drain not taken, in an early return, inside
// an Option, a Box or a struct (after the struct's own drop), and a Vec of Vecs outer then inner (#446)
struct P(u8);
impl Drop for P {
    fn drop(&mut self) {
        print!("{} ", self.0);
    }
}

struct S {
    name: P,
    v: Vec<P>,
}
impl Drop for S {
    fn drop(&mut self) {
        print!("S ");
    }
}

#[derive(Clone)]
struct C(u8);
impl Drop for C {
    fn drop(&mut self) {
        print!("{} ", self.0);
    }
}

fn early(b: bool) -> u8 {
    let _v = vec![P(1), P(2), P(3)];
    if b {
        return 5;
    }
    print!("late ");
    6
}

fn main() {
    // scope end, drop(v), reassignment
    { let _v = vec![P(1), P(2), P(3)]; }
    println!("| scope");
    { let v = vec![P(1), P(2), P(3)]; drop(v); }
    println!("| drop");
    { let _a = [P(1), P(2), P(3)]; }
    println!("| array");
    { let _t = (P(1), P(2)); }
    println!("| tuple");
    {
        let mut v = vec![P(1), P(2)];
        print!("assign: ");
        v = vec![P(3)];
        print!("/ ");
        let _ = &v;
    }
    println!("| assign");
    // truncate, clear, resize
    {
        let mut v = vec![P(1), P(2), P(3), P(4), P(5)];
        v.truncate(2);
        print!("/ ");
    }
    println!("| truncate");
    {
        let mut v = vec![P(1), P(2), P(3)];
        v.clear();
        print!("/ {} ", v.len());
    }
    println!("| clear");
    // drain: the unconsumed part, a middle range, a range not taken from at all
    {
        let mut v = vec![P(1), P(2), P(3), P(4)];
        {
            let mut d = v.drain(..);
            d.next();
            print!("/ ");
        }
        print!("/ {} ", v.len());
    }
    println!("| drain(..)");
    {
        let mut v = vec![P(1), P(2), P(3), P(4), P(5)];
        v.drain(1..4);
        print!("/ ");
    }
    println!("| drain(1..4)");
    // pop in a loop (last to first, as std)
    {
        let mut v = vec![P(1), P(2), P(3)];
        while let Some(x) = v.pop() {
            drop(x);
        }
        print!("/ ");
    }
    println!("| pop");
    // retain / dedup_by_key / split_off / append
    {
        let mut v = vec![P(1), P(2), P(3), P(4), P(5)];
        v.retain(|p| p.0 % 2 == 0);
        print!("/ ");
    }
    println!("| retain");
    {
        let mut v = vec![P(1), P(2), P(3), P(4)];
        let w = v.split_off(2);
        drop(v);
        print!("/ ");
        drop(w);
    }
    println!("| split_off");
    {
        let mut v = vec![P(1), P(2)];
        let mut w = vec![P(3), P(4)];
        v.append(&mut w);
        drop(w);
        print!("/ ");
    }
    println!("| append");
    // early return
    print!("{} ", early(true));
    println!("| return");
    print!("{} ", early(false));
    println!("| no return");
    // nested and inside other values
    { let _v = vec![vec![P(1), P(2)], vec![], vec![P(3), P(4), P(5)]]; }
    println!("| Vec<Vec<P>>");
    { let _v = vec![(P(1), P(2)), (P(3), P(4))]; }
    println!("| Vec<(P, P)>");
    { let _v = vec![[P(1), P(2)], [P(3), P(4)]]; }
    println!("| Vec<[P; 2]>");
    { let _o = Some(vec![P(1), P(2), P(3)]); }
    println!("| Option<Vec<P>>");
    { let _b = Box::new(vec![P(1), P(2)]); }
    println!("| Box<Vec<P>>");
    { let _s = S { name: P(0), v: vec![P(1), P(2), P(3)] }; }
    println!("| struct field");
    {
        let mut v: Vec<P> = Vec::new();
        for i in 1..=4 {
            v.push(P(i));
        }
    }
    println!("| pushed");
    {
        let mut v = vec![C(1), C(2), C(3), C(4)];
        v.resize(1, C(9));
        print!("/ ");
    }
    println!("| resize shrink");
    {
        let mut v = vec![C(1)];
        v.resize(3, C(9));
        print!("/ ");
    }
    println!("| resize grow");
    {
        let v = vec![C(9); 3];
        print!("/ ");
        drop(v);
        let w = vec![C(8); 0];
        print!("/ {} ", w.len());
    }
    println!("| vec![x; n]");
    {
        let mut it = [C(1), C(2), C(3), C(4)].into_iter();
        it.next();
        print!("/ ");
    }
    println!("| array IntoIter");
    {
        let mut it = vec![C(1), C(2), C(3)].into_iter().peekable();
        it.peek();
        print!("/ ");
    }
    println!("| Peekable");
    {
        let mut v = vec![C(1), C(2)];
        let old = std::mem::replace(&mut v, vec![C(3), C(4)]);
        drop(old);
        print!("/ ");
    }
    println!("| mem::replace");
    {
        let mut v = vec![C(1), C(2), C(3), C(4)];
        for x in v.drain(..) {
            if x.0 == 2 {
                break;
            }
        }
        print!("/ ");
    }
    println!("| drain break");
    {
        let v: Vec<Box<C>> = vec![Box::new(C(1)), Box::new(C(2))];
        drop(v);
    }
    println!("| Vec<Box<C>>");
    {
        let r: Result<Vec<C>, u8> = Ok(vec![C(1), C(2)]);
        drop(r);
    }
    println!("| Result<Vec<C>>");
}
