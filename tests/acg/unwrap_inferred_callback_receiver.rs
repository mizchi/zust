use std::marker::PhantomData;

struct Ident<C>(u32, PhantomData<C>);

trait Code {
    fn code() -> u32;
}

impl Code for u32 {
    fn code() -> u32 { 7 }
}

impl Code for u16 {
    fn code() -> u32 { 9 }
}

struct Root;

impl Root {
    fn value<C: Code>(&self) -> Ident<C> {
        Ident(C::code(), PhantomData)
    }
}

thread_local! {
    static ROOT: Root = Root;
}

impl<C: Code> Ident<C> {
    fn empty() -> Self {
        Ident(22, PhantomData)
    }

    fn typed() -> Self {
        ROOT.try_with(Root::value).unwrap_or_else(|_| Self::empty())
    }
}

fn main() {
    println!("{} {}", Ident::<u32>::typed().0, Ident::<u16>::typed().0);
}
