// Two operator impls for one reference type, told apart by the right operand (curve25519-dalek's
// `&EdwardsPoint + &AffineNielsPoint`, whose Output is another type), also where the left operand is a
// qualified path's call (`&<E>::identity()`) and the right one a generic method's result.
use std::ops::Add;

#[derive(Clone, Copy, Debug, Default)]
struct E(u32);
#[derive(Clone, Copy, Debug, Default)]
struct A(u32);
#[derive(Clone, Copy, Debug)]
struct C(u32);

impl C {
    fn as_extended(&self) -> E {
        E(self.0)
    }
}

impl E {
    fn identity() -> E {
        E(0)
    }
}

impl<'a, 'b> Add<&'b E> for &'a E {
    type Output = E;
    fn add(self, o: &'b E) -> E {
        E(self.0 + o.0)
    }
}

impl<'a, 'b> Add<&'b A> for &'a E {
    type Output = C;
    fn add(self, o: &'b A) -> C {
        C(self.0 + o.0 * 10)
    }
}

#[derive(Clone, Copy, Default)]
struct Table<T>([T; 4]);

impl<T: Copy> Table<T> {
    fn select(&self, i: usize) -> T {
        self.0[i]
    }
}

struct Tables([Table<A>; 2]);

impl Tables {
    fn base(&self) -> E {
        (&<E>::identity() + &self.0[0].select(1)).as_extended()
    }

    fn mul(&self) -> E {
        let tables = &self.0;
        let mut p = E::identity();
        for i in 0..2 {
            p = (&p + &tables[i].select(i)).as_extended();
        }
        p
    }
}

fn f1(a: &A) -> E {
    (&E(0) + a).as_extended()
}

fn f2(a: &A) -> C {
    &E(0) + a
}

fn f3(a: &A) -> E {
    let c = &E(0) + a;
    c.as_extended()
}

fn main() {
    let a = A(2);
    println!("{:?} {:?} {:?}", f1(&a), f2(&a), f3(&a));
    let same = &E(3) + &E(4);
    println!("{same:?}");
    let t = Tables([Table([A(1), A(2), A(3), A(4)]); 2]);
    println!("{:?} {:?}", t.base(), t.mul());
}
