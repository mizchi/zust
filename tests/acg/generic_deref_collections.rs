// Collections and arrays behind a generic Deref, as arrayvec, aligned-vec and rav1e use them.

// rav1e: zipped ArrayVecs collected into one that sorts by a field
mod sort_through_deref {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Md {
        N,
        G,
    }
    #[derive(Clone, Copy, Debug, Default)]
    struct Mv(i16);
    struct AV<T, const N: usize> {
        v: Vec<T>,
    }
    impl<T, const N: usize> FromIterator<T> for AV<T, N> {
        fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self {
            AV {
                v: i.into_iter().take(N).collect(),
            }
        }
    }
    impl<T, const N: usize> AV<T, N> {
        fn new() -> Self {
            AV { v: Vec::new() }
        }
        fn push(&mut self, t: T) {
            self.v.push(t);
        }
    }
    impl<T, const N: usize> std::ops::Deref for AV<T, N> {
        type Target = [T];
        fn deref(&self) -> &[T] {
            &self.v
        }
    }
    impl<T, const N: usize> std::ops::DerefMut for AV<T, N> {
        fn deref_mut(&mut self) -> &mut [T] {
            &mut self.v
        }
    }
    impl<T, const N: usize> IntoIterator for AV<T, N> {
        type Item = T;
        type IntoIter = std::vec::IntoIter<T>;
        fn into_iter(self) -> Self::IntoIter {
            self.v.into_iter()
        }
    }
    pub fn main() {
        let mut set = AV::<(Md, usize), 20>::new();
        let mut mvs = AV::<[Mv; 2], 20>::new();
        let mut sat = AV::<u32, 20>::new();
        set.push((Md::N, 1));
        mvs.push([Mv(1), Mv(2)]);
        sat.push(7);
        set.push((Md::G, 0));
        mvs.push([Mv(3), Mv(4)]);
        sat.push(5);
        let mut s = Iterator::map(
            Iterator::zip(Iterator::zip(IntoIterator::into_iter(set), mvs), sat),
            |((a, b), c)| (a, b, c),
        )
        .collect::<AV<_, 20>>();
        if 1 != s.len() {
            s.sort_by_key(|((_m, _i), _v, t)| *t);
        }
        s.iter()
            .take(1)
            .for_each(|&((m, i), v, _s)| println!("{:?} {} {:?}", m, i, v));
    }
}

// The item of `AV<_, 20>` is the iterator's reference
mod collect_with_inferred_item {
    #[derive(Debug)]
    struct AV<T, const N: usize> {
        v: Vec<T>,
    }
    impl<T, const N: usize> FromIterator<T> for AV<T, N> {
        fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self {
            AV {
                v: i.into_iter().take(N).collect(),
            }
        }
    }
    struct It<T> {
        v: Vec<T>,
    }
    impl<T> IntoIterator for It<T> {
        type Item = T;
        type IntoIter = std::vec::IntoIter<T>;
        fn into_iter(self) -> Self::IntoIter {
            self.v.into_iter()
        }
    }
    pub fn main() {
        println!("{:?}", IntoIterator::into_iter(&[3u8]).collect::<AV<_, 20>>());
    }
}

// The item of `AV<_, 20>` is the closure's result
mod collect_of_map {
    #[derive(Debug)]
    struct AV<T, const N: usize> {
        v: Vec<T>,
    }
    impl<T, const N: usize> FromIterator<T> for AV<T, N> {
        fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self {
            AV {
                v: i.into_iter().take(N).collect(),
            }
        }
    }
    struct It<T> {
        v: Vec<T>,
    }
    impl<T> IntoIterator for It<T> {
        type Item = T;
        type IntoIter = std::vec::IntoIter<T>;
        fn into_iter(self) -> Self::IntoIter {
            self.v.into_iter()
        }
    }
    pub fn main() {
        let mut a = [3u16];
        let x = (&mut a).into_iter().map(|x| *x + 1).collect::<AV<_, 20>>();
        println!("{:?}", x);
    }
}

// rav1e: a slice of the aligned buffer to be initialized
mod aligned_slice {
    use std::mem::MaybeUninit;
    use std::ops::{Deref, DerefMut};
    #[repr(C)]
    struct Al<A, T: ?Sized> {
        _a: [A; 0],
        value: T,
    }
    struct A64;
    impl<A, T: ?Sized> Deref for Al<A, T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.value
        }
    }
    impl<A, T: ?Sized> DerefMut for Al<A, T> {
        fn deref_mut(&mut self) -> &mut T {
            &mut self.value
        }
    }
    const M: usize = 4;
    type Eb<T> = Al<A64, [MaybeUninit<T>; 4 * M + 1]>;
    unsafe fn aim<T>(s: &mut [MaybeUninit<T>]) -> &mut [T] {
        unsafe { &mut *(s as *mut [MaybeUninit<T>] as *mut [T]) }
    }
    struct Ie<'a, T>(&'a [T], &'a [T]);
    impl<'a, T: Copy> Ie<'a, T> {
        fn new(eb: &'a mut Eb<T>, l: usize, a: usize) -> Self {
            let left = unsafe {
                let b = 2 * M - l;
                let e = 2 * M + 1 + a;
                aim(&mut eb[b..e])
            };
            let (l, a) = left.split_at(l);
            Ie(l, a)
        }
    }
    pub fn main() {
        let mut e: Eb<u8> = Al {
            _a: [],
            value: [MaybeUninit::new(7); 4 * M + 1],
        };
        let i = Ie::new(&mut e, 2, 1);
        println!("{:?} {:?}", i.0, i.1);
    }
}

// An index range through DerefMut
mod aligned_index {
    use std::ops::{Deref, DerefMut};
    struct Al<A, T: ?Sized> {
        _a: [A; 0],
        value: T,
    }
    struct A64;
    impl<A, T: ?Sized> Deref for Al<A, T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.value
        }
    }
    impl<A, T: ?Sized> DerefMut for Al<A, T> {
        fn deref_mut(&mut self) -> &mut T {
            &mut self.value
        }
    }
    fn f(e: &mut Al<A64, [u8; 5]>) {
        let s = &mut e[1..3];
        s[0] = 9;
    }
    pub fn main() {
        let mut e: Al<A64, [u8; 5]> = Al { _a: [], value: [7; 5] };
        f(&mut e);
        println!("{:?}", *e);
    }
}

// rav1e: a stack of candidate vectors
mod nested_arrayvec {
    #[derive(Debug)]
    struct Av<T, const N: usize> {
        v: Vec<T>,
    }
    impl<T, const N: usize> Av<T, N> {
        fn new() -> Self {
            Av { v: vec![] }
        }
        fn push(&mut self, t: T) {
            self.v.push(t)
        }
    }
    impl<T, const N: usize> std::ops::Deref for Av<T, N> {
        type Target = [T];
        fn deref(&self) -> &[T] {
            &self.v
        }
    }
    impl<T, const N: usize> std::ops::DerefMut for Av<T, N> {
        fn deref_mut(&mut self) -> &mut [T] {
            &mut self.v
        }
    }
    #[derive(Clone, Copy, Debug, Default)]
    struct Mv(i16);
    #[derive(Clone, Copy, Debug)]
    struct Cmv {
        this_mv: Mv,
        comp_mv: Mv,
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Md {
        A,
        B,
    }
    fn go<T: Copy>(t: T, n: usize) -> i16 {
        let mut st = Av::<Av<Cmv, 9>, 7>::new();
        let mut set = Av::<(Md, usize), 20>::new();
        let mut k = 0;
        for i in 0..n {
            let mut mv_stack = Av::<Cmv, 9>::new();
            mv_stack.push(Cmv {
                this_mv: Mv(i as i16),
                comp_mv: Mv(2),
            });
            st.push(mv_stack);
            set.push((Md::A, i));
            if i > 1 {
                set.push((Md::B, i));
            }
        }
        set.iter().for_each(|&(m, i)| {
            let mvs = match m {
                Md::A => {
                    if !st[i].is_empty() {
                        [st[i][0].this_mv, st[i][0].comp_mv]
                    } else {
                        [Mv::default(); 2]
                    }
                }
                _ => [Mv(9); 2],
            };
            k += mvs[0].0 + mvs[1].0;
            let _ = t;
        });
        k
    }
    pub fn main() {
        println!("{}", go(1u8, 3));
    }
}

// A field of an element of an ArrayVec in an ArrayVec, in a closure
mod field_through_two {
    #[derive(Debug)]
    struct Av<T, const N: usize> {
        v: Vec<T>,
    }
    impl<T, const N: usize> Av<T, N> {
        fn new() -> Self {
            Av { v: vec![] }
        }
        fn push(&mut self, t: T) {
            self.v.push(t)
        }
    }
    impl<T, const N: usize> std::ops::Deref for Av<T, N> {
        type Target = [T];
        fn deref(&self) -> &[T] {
            &self.v
        }
    }
    impl<T, const N: usize> std::ops::DerefMut for Av<T, N> {
        fn deref_mut(&mut self) -> &mut [T] {
            &mut self.v
        }
    }
    #[derive(Clone, Copy, Debug, Default)]
    struct Mv(i16);
    #[derive(Clone, Copy, Debug)]
    struct Cmv {
        this_mv: Mv,
        comp_mv: Mv,
    }
    pub fn main() {
        let mut st = Av::<Av<Cmv, 9>, 7>::new();
        let mut s = Av::<Cmv, 9>::new();
        s.push(Cmv {
            this_mv: Mv(3),
            comp_mv: Mv(2),
        });
        st.push(s);
        let i = 0;
        let f = || {
            let a = st[i][0].this_mv;
            a
        };
        println!("{:?}", f());
    }
}

fn main() {
    sort_through_deref::main();
    collect_with_inferred_item::main();
    collect_of_map::main();
    aligned_slice::main();
    aligned_index::main();
    nested_arrayvec::main();
    field_through_two::main();
}
