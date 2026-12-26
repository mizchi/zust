use hidden::Fragment;
use std::borrow::Cow;

mod hidden {
    use std::borrow::Cow;
    pub trait Fragment {
        fn span(&self) -> Option<u8> {
            None
        }
    }
    impl<T: ?Sized + ToOwned + Fragment> Fragment for Cow<'_, T> {
        fn span(&self) -> Option<u8> {
            (**self).span()
        }
    }
}

trait Spanned {
    fn span(&self) -> u8;
}
trait Token {}
impl<T: Token + ?Sized> Spanned for T {
    fn span(&self) -> u8 {
        22
    }
}

#[derive(Clone)]
struct Callable;
impl Token for Callable {}

fn main() {
    let with: Cow<'_, Callable> = Cow::Owned(Callable);
    let span: u8 = with.span();
    println!("{}", span);
}
