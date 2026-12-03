// An impl's const generic parameter in an associated const's type and initializer (arrayvec's MakeMaybeUninit,
// zlib-rs's TreeDesc::<N>::EMPTY)
use std::mem::MaybeUninit;

struct MakeMaybeUninit<T, const N: usize>(std::marker::PhantomData<fn() -> T>);
impl<T, const N: usize> MakeMaybeUninit<T, N> {
    const VALUE: MaybeUninit<T> = MaybeUninit::uninit();
    const ARRAY: [MaybeUninit<T>; N] = [Self::VALUE; N];
}

struct S<const N: usize>;
impl<const N: usize> S<N> {
    const LEN: usize = N * 2;
    const ZEROS: [u8; N] = [0; N];
}

#[derive(Clone, Copy)]
struct TreeDesc<const N: usize> {
    tree: [u16; N],
    max: usize,
}
impl<const N: usize> TreeDesc<N> {
    const EMPTY: Self = Self { tree: [0; N], max: 0 };
}
struct St {
    a: TreeDesc<5>,
    b: TreeDesc<3>,
}

fn get<const M: usize>() -> usize {
    S::<M>::LEN
}

fn main() {
    let a = MakeMaybeUninit::<u32, 4>::ARRAY;
    let z = S::<4>::ZEROS;
    println!("{} {} {}", a.len(), S::<3>::LEN, z.len());
    let st = St { a: TreeDesc::<5>::EMPTY, b: TreeDesc::EMPTY };
    println!("{} {} {}", st.a.tree.len(), st.b.tree.len(), st.a.max + st.b.max);
    println!("{}", get::<7>());
}
