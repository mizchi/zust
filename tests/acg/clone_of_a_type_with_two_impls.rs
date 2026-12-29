// A type with a Clone impl for a sized parameter and another for a slice, aligned-vec's `ABox<T>` and `ABox<[T]>`: the
// value's own is called, by a method call, a derived clone and a container's.
use std::marker::PhantomData;

trait Align {
    const N: usize;
}

struct Eight;

impl Align for Eight {
    const N: usize = 8;
}

struct ABox<T: ?Sized, A: Align>(Box<T>, PhantomData<A>);

impl<T: Clone, A: Align> Clone for ABox<T, A> {
    fn clone(&self) -> Self {
        println!("sized {}", A::N);
        ABox(Box::new((*self.0).clone()), PhantomData)
    }
}

impl<T: Clone, A: Align> Clone for ABox<[T], A> {
    fn clone(&self) -> Self {
        println!("slice {}", A::N);
        ABox(self.0.to_vec().into_boxed_slice(), PhantomData)
    }
}

#[derive(Clone)]
struct Pair<T: Clone> {
    a: ABox<[T], Eight>,
    b: ABox<T, Eight>,
}

#[derive(Clone)]
enum Either {
    Many(ABox<[String], Eight>),
    One(ABox<String, Eight>),
}

fn many(xs: &[&str]) -> ABox<[String], Eight> {
    ABox(
        xs.iter().map(|x| x.to_string()).collect::<Vec<_>>().into_boxed_slice(),
        PhantomData,
    )
}

fn main() {
    let p = Pair {
        a: ABox(vec![1u8, 2].into_boxed_slice(), PhantomData),
        b: ABox(Box::new(5u8), PhantomData),
    };
    let q = p.clone();
    println!("{:?} {}", q.a.0, q.b.0);
    let v = vec![many(&["x", "y"])];
    let w = v.clone();
    println!("{:?} {:?}", v[0].0, w[0].0);
    let o = Some(p.a.clone());
    println!("{:?}", o.clone().unwrap().0);
    for e in [
        Either::Many(many(&["z"])),
        Either::One(ABox(Box::new("s".to_string()), PhantomData)),
    ] {
        match e.clone() {
            Either::Many(m) => println!("{:?}", m.0),
            Either::One(s) => println!("{:?}", s.0),
        }
    }
}
