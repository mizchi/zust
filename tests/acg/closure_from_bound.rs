use std::ffi::{OsStr, OsString};
use std::marker::PhantomData;

trait Parser: Sized {
    type Value;
    fn map<T, F>(self, func: F) -> Mapped<Self, F>
    where
        T: Send + Sync + Clone,
        F: Fn(Self::Value) -> T + Clone,
    {
        Mapped(self, func)
    }
}

struct Original;
impl Parser for Original {
    type Value = OsString;
}

struct Mapped<P, F>(P, F);
struct Infer<T>(PhantomData<T>);

trait Create {
    fn create(&self);
}

impl<T> Create for &&&&Infer<T>
where
    T: From<OsString> + Clone + Send + Sync + std::fmt::Debug + 'static,
{
    fn create(&self) {
        let mapped = Original.map(|s| T::from(s));
        println!("{:?}", (mapped.1)(OsString::from("owned")));
    }
}

fn borrowed<T>()
where
    T: for<'s> From<&'s OsStr> + Clone + Send + Sync + std::fmt::Debug + 'static,
{
    let mapped = Original.map(|s| T::from(&s));
    println!("{:?}", (mapped.1)(OsString::from("borrowed")));
}

fn main() {
    let inf = Infer::<OsString>(PhantomData);
    (&&&&inf).create();
    borrowed::<OsString>();
}
