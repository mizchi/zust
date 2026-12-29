// Methods whose receiver is a type parameter, a reference to one or an associated type, found where an own method,
// a trait implemented for references, or a blanket impl for `?Sized` types has the same name or competes.

// `as_str` of a trait implemented for `&String` and `&str`, next to String's own
mod trait_for_ref_string {
    trait Arg {
        fn as_str(&self) -> Result<&str, i32>;
    }
    impl Arg for &str {
        fn as_str(&self) -> Result<&str, i32> {
            Ok(self)
        }
    }
    impl Arg for &String {
        fn as_str(&self) -> Result<&str, i32> {
            Ok(self)
        }
    }
    fn a(s: &String) -> usize {
        s.as_str().len()
    }
    fn b(s: &&String) -> usize {
        (*s).as_str().len()
    }
    fn c(s: String) -> usize {
        s.as_str().len()
    }
    fn t(s: impl AsRef<str>) -> usize {
        s.as_ref().len()
    }
    pub fn main() {
        let s = String::from("GhI");
        println!("{} {} {}", a(&s), b(&&s), c(s.clone()));
        println!("{}", t(&s));
        println!("{}", t(&&s));
        println!("{}", t(s));
    }
}

mod by_value_for_ref {
    trait Arg {
        fn as_str(self) -> i32;
    }
    impl Arg for &String {
        fn as_str(self) -> i32 {
            7
        }
    }
    trait Other {
        fn n(&self) -> usize;
    }
    impl Other for &u8 {
        fn n(&self) -> usize {
            1
        }
    }
    fn t<T: AsRef<str>>(s: T) -> usize {
        s.as_ref().len()
    }
    fn r<T: AsRef<str>>(s: &T) -> usize {
        s.as_ref().len()
    }
    fn i(s: impl Into<Box<str>>) -> Box<str> {
        s.into()
    }
    pub fn main() {
        let s = String::from("GhI");
        println!("{} {} {}", t(&s), t(&&s), t(s.clone()));
        println!("{} {} {}", r(&s), r(&&s), r(&&&s));
        println!("{} {}", i("ab"), i(s.clone()));
        println!("{} {}", Arg::as_str(&s), (&1u8).n());
    }
}

mod name_of_owned {
    trait Arg {
        fn as_str(&self) -> Result<&str, i32>;
        fn n(&self) -> usize;
    }
    impl Arg for &String {
        fn as_str(&self) -> Result<&str, i32> {
            Ok(self)
        }
        fn n(&self) -> usize {
            self.len()
        }
    }
    trait ToSnake: ToOwned {
        fn to_snake(&self) -> Self::Owned;
    }
    impl ToSnake for str {
        fn to_snake(&self) -> String {
            self.to_lowercase()
        }
    }
    fn sanitize(s: impl AsRef<str>) -> String {
        let i = s.as_ref();
        format!("_{i}")
    }
    fn to_snake(s: impl AsRef<str>) -> String {
        sanitize(s.as_ref().to_snake())
    }
    pub fn main() {
        let s = String::from("GhI");
        println!("{} {}", to_snake(&s), to_snake(&&s));
        let b: Box<str> = "MnO".into();
    }
}

// an associated type's bound has the fn in a supertrait, the instance's type has an own fn of that name
mod declared_supertrait {
    trait SliceWrapper<T> {
        fn slice(&self) -> &[T];
    }
    trait SliceWrapperMut<T>: SliceWrapper<T> {
        fn slice_mut(&mut self) -> &mut [T];
    }
    trait AllocatedSlice<T>: SliceWrapperMut<T> + SliceWrapper<T> + Default {}
    impl<T, U> AllocatedSlice<T> for U where U: SliceWrapperMut<T> + SliceWrapper<T> + Default {}
    trait Allocator<T> {
        type AllocatedMemory: AllocatedSlice<T>;
        fn alloc_cell(&mut self, n: usize) -> Self::AllocatedMemory;
    }
    #[derive(Default)]
    struct WrapBox<T>(Vec<T>);
    impl<T> SliceWrapper<T> for WrapBox<T> {
        fn slice(&self) -> &[T] {
            &self.0
        }
    }
    impl<T> SliceWrapperMut<T> for WrapBox<T> {
        fn slice_mut(&mut self) -> &mut [T] {
            &mut self.0
        }
    }
    struct Std;
    impl<T> WrapBox<T> {
        fn slice(&self) -> u8 {
            3
        }
    }
    impl<T: Clone + Default> Allocator<T> for Std {
        type AllocatedMemory = WrapBox<T>;
        fn alloc_cell(&mut self, n: usize) -> WrapBox<T> {
            WrapBox(vec![T::default(); n])
        }
    }
    #[derive(Clone, Copy, Default, Debug)]
    struct Code {
        v: u16,
    }
    struct Group<A: Allocator<u32>, B: Allocator<Code>> {
        htrees: A::AllocatedMemory,
        codes: B::AllocatedMemory,
    }
    trait Window {
        fn of(c: &[Code]) -> &Self;
    }
    impl Window for [Code; 2] {
        fn of(c: &[Code]) -> &Self {
            c[..2].try_into().unwrap()
        }
    }
    fn table_window<T: Window>(c: &[Code], offset: Option<usize>) -> &T {
        T::of(&c[offset.unwrap_or(0)..])
    }
    #[inline(always)]
    fn huffman_window<A: Allocator<u32>, B: Allocator<Code>, T: Window>(group: &Group<A, B>, index: usize) -> &T {
        let offset = group.htrees.slice().get(index).map(|o| *o as usize);
        table_window(group.codes.slice(), offset)
    }
    pub fn main() {
        let mut a = Std;
        let mut g: Group<Std, Std> = Group {
            htrees: a.alloc_cell(2),
            codes: a.alloc_cell(4),
        };
        g.htrees.slice_mut()[1] = 2;
        g.codes.slice_mut()[2].v = 7;
        let w: &[Code; 2] = huffman_window(&g, 1);
        println!("{:?}", w);
    }
}

mod supertrait_as_mut {
    trait ResizableVec<T>: AsMut<[T]> {
        fn resize(&mut self, n: usize, v: T);
        fn len(&self) -> usize;
    }
    impl<T: Clone> ResizableVec<T> for Vec<T> {
        fn resize(&mut self, n: usize, v: T) {
            Self::resize(self, n, v);
        }
        fn len(&self) -> usize {
            self.len()
        }
    }
    trait Data: Sized + Default + Clone {
        fn read_slice(read: &mut impl std::io::Read, s: &mut [Self]) -> Result<(), String>;
        fn read_into(
            read: &mut impl std::io::Read,
            data: &mut impl ResizableVec<Self>,
            n: usize,
        ) -> Result<(), String> {
            let a = data.len();
            data.resize(a + n, Self::default());
            Self::read_slice(read, &mut data.as_mut()[a..a + n])?;
            Ok(())
        }
    }
    impl Data for u8 {
        fn read_slice(read: &mut impl std::io::Read, s: &mut [Self]) -> Result<(), String> {
            read.read_exact(s).map_err(|e| e.to_string())
        }
    }
    pub fn main() {
        let mut v = vec![7u8];
        u8::read_into(&mut &[1u8, 2, 3][..], &mut v, 2).unwrap();
        println!("{v:?}");
    }
}

mod impl_as_mut {
    trait V<T>: AsMut<[T]> {
        fn len(&self) -> usize;
    }
    impl<T: Clone> V<T> for Vec<T> {
        fn len(&self) -> usize {
            self.len()
        }
    }
    fn a(d: &mut impl V<u8>) {
        d.as_mut()[1..3].copy_from_slice(&[8, 9]);
    }
    pub fn main() {
        let mut v = vec![7u8; 4];
        a(&mut v);
        println!("{v:?} {}", V::len(&v));
    }
}

// a blanket impl for `?Sized` types called on `&mut dyn Read`
mod dyn_blanket {
    use std::io::{self, Read, Write};
    pub trait ReadExt: Read {
        fn read_u16(&mut self) -> io::Result<u16> {
            let mut b = [0u8; 2];
            self.read_exact(&mut b)?;
            Ok(u16::from_le_bytes(b))
        }
    }
    impl<R: Read + ?Sized> ReadExt for R {}
    pub trait WriteExt: Write {
        fn write_u16(&mut self, n: u16) -> io::Result<()> {
            self.write_all(&n.to_le_bytes())
        }
    }
    impl<W: Write + ?Sized> WriteExt for W {}
    fn read(r: &mut dyn Read) -> io::Result<(u16, u16)> {
        let a = r.read_u16()?;
        Ok((a, r.read_u16()?))
    }
    fn write(w: &mut dyn Write) -> io::Result<()> {
        w.write_u16(1)?;
        w.write_u16(258)
    }
    fn boxed(mut r: Box<dyn Read>) -> io::Result<u16> {
        r.read_u16()
    }
    fn generic<R: Read + ?Sized>(r: &mut R) -> io::Result<u16> {
        r.read_u16()
    }
    fn sized<R: Read>(mut r: R) -> io::Result<u16> {
        r.read_u16()?;
        r.read_u16()
    }
    pub fn main() -> io::Result<()> {
        let bytes: Vec<u8> = Read::bytes(&b"xyz"[..]).map(|b| b.unwrap()).collect();
        println!("{bytes:?}");
        let mut out = vec![];
        write(&mut out)?;
        println!("{out:?} {:?}", read(&mut &out[..])?);
        println!(
            "{} {} {}",
            boxed(Box::new(io::Cursor::new(out.clone())))?,
            generic(&mut &out[2..])?,
            sized(&mut &out[..])?
        );
        Ok(())
    }
}

fn main() {
    trait_for_ref_string::main();
    by_value_for_ref::main();
    name_of_owned::main();
    declared_supertrait::main();
    supertrait_as_mut::main();
    impl_as_mut::main();
    dyn_blanket::main();
}
