// `Self::with_capacity(..)` / `Graph::with_capacity(..)` with a trait impl's fn of the name indexed before the inherent
// one (petgraph's `impl Create for Graph` in data.rs before graph_impl's `impl Graph`): the inherent fn, as rustc's path
// lookup takes inherent items first; the trait impl's own `Self::with_capacity` calls the inherent one, not itself.
// Only for a path whose type may be the inherent fn's: `S::<u16>::f` beside `impl Tr for S<u8>` and `impl S<u8>` is
// `impl S<u16>`'s, called or taken as a fn pointer. And only where the inherent impl's implicit `T: Sized` holds:
// `U::<str>::f` beside `impl<T: ?Sized> Tr for U<T>` and `impl<T> U<T>` is the trait impl's, as is `Self::f3(0)` in
// such a trait impl's body, which rustc reads with `T: ?Sized` whatever the instance's T
pub trait EdgeType {}
impl EdgeType for () {}
pub trait IndexType: Copy {}
impl IndexType for u32 {}
pub trait Create: Default {
    fn with_capacity(n: usize, e: usize) -> Self;
}
impl<N, E, Ty: EdgeType, Ix: IndexType> Create for Graph<N, E, Ty, Ix> {
    fn with_capacity(n: usize, e: usize) -> Self {
        println!("trait {n} {e}");
        Self::with_capacity(n, e)
    }
}
pub struct Graph<N, E, Ty, Ix> {
    n: Vec<(N, Ix)>,
    e: Vec<E>,
    t: std::marker::PhantomData<Ty>,
}
impl<N, E, Ty, Ix> Graph<N, E, Ty, Ix> {
    pub fn with_capacity(n: usize, e: usize) -> Self {
        println!("inherent {n} {e}");
        Graph { n: Vec::with_capacity(n), e: Vec::with_capacity(e), t: std::marker::PhantomData }
    }
}
impl<N, E, Ty, Ix> Default for Graph<N, E, Ty, Ix> {
    fn default() -> Self {
        Self::with_capacity(0, 0)
    }
}
fn by_path<N, E>() -> Graph<N, E, (), u32> {
    Graph::with_capacity(1, 2)
}
struct S<T>(T);
trait Tr {
    fn f(x: u8) -> u8;
}
impl Tr for S<u8> {
    fn f(x: u8) -> u8 {
        x + 1
    }
}
impl S<u8> {
    fn f(x: u8) -> u8 {
        x + 2
    }
}
impl S<u16> {
    fn f(x: u8) -> u8 {
        x + 3
    }
}
struct U<T: ?Sized>(*const T);
impl<T: ?Sized> Tr for U<T> {
    fn f(_: u8) -> u8 {
        4
    }
}
impl<T: ?Sized> U<T> {
    fn g() -> u8 {
        <Self as Tr>::f(0) + 10
    }
}
impl<T: ?Sized> U<T> {
    fn h() -> u8 {
        <Self as Tr>::f(1)
    }
}
trait Tr3 {
    fn f3(x: u8) -> u8;
    fn g3() -> u8;
}
impl<T: ?Sized> Tr3 for U<T> {
    fn f3(x: u8) -> u8 {
        x + 8
    }
    fn g3() -> u8 {
        Self::f3(0)
    }
}
impl<T> U<T> {
    fn f(_: u8) -> u8 {
        5
    }
    fn f3(x: u8) -> u8 {
        x + 9
    }
}
fn main() {
    let u: fn(u8) -> u8 = U::<str>::f;
    let v: fn(u8) -> u8 = U::<u8>::f;
    println!("{} {} {} {} {} {} {}", u(0), v(0), U::<str>::f(0), U::<u8>::f(0), U::<u8>::g(), U::<str>::h(), U::<u8>::h());
    println!("{} {} {}", <U<str> as Tr3>::g3(), <U<u8> as Tr3>::g3(), U::<u8>::f3(1));
    let f: fn(u8) -> u8 = S::<u16>::f;
    let g: fn(u8) -> u8 = S::<u8>::f;
    let h: fn(u8) -> u8 = <S<u8> as Tr>::f;
    println!("{} {} {} {} {} {}", f(0), g(0), h(0), S::<u16>::f(10), S::<u8>::f(10), <S<u8> as Tr>::f(10));
    let g: Graph<u8, u8, (), u32> = Default::default();
    let h = <Graph<u8, u8, (), u32> as Create>::with_capacity(3, 4);
    let k: Graph<i8, i8, (), u32> = by_path();
    let s: Graph<String, (), String, ()> = Graph::with_capacity(5, 6);
    println!("{} {} {} {}", g.n.len() + g.e.len(), h.n.capacity() >= 3, k.e.capacity() >= 2, s.n.is_empty());
}
