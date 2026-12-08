// A trait with blanket impls told apart by its arguments (clap's IntoResettable): the method of a parameter
// `impl IntoResettable<Str>` is the impl the bound's arguments name, though `&str` fits both blanket impls; so is a
// path that writes them. An impl header whose self type writes `'static` keeps that region.
#[derive(Debug, Clone)]
struct Str(&'static str);
impl From<&'static str> for Str {
    fn from(s: &'static str) -> Str {
        Str(s)
    }
}

#[derive(Debug)]
enum Resettable<T> {
    Value(T),
    Reset,
}

impl<T> Resettable<T> {
    fn into_option(self) -> Option<T> {
        match self {
            Resettable::Value(t) => Some(t),
            Resettable::Reset => None,
        }
    }
}

trait IntoResettable<T> {
    fn into_resettable(self) -> Resettable<T>;
}

impl IntoResettable<Str> for Option<&'static str> {
    fn into_resettable(self) -> Resettable<Str> {
        match self {
            Some(s) => Resettable::Value(s.into()),
            None => Resettable::Reset,
        }
    }
}

impl<I: Into<String>> IntoResettable<String> for I {
    fn into_resettable(self) -> Resettable<String> {
        Resettable::Value(self.into())
    }
}

impl<I: Into<Str>> IntoResettable<Str> for I {
    fn into_resettable(self) -> Resettable<Str> {
        Resettable::Value(self.into())
    }
}

struct Arg {
    long: Option<Str>,
    help: Option<String>,
}

impl Arg {
    fn long(mut self, l: impl IntoResettable<Str>) -> Self {
        self.long = l.into_resettable().into_option();
        self
    }
    fn help(mut self, h: impl IntoResettable<String>) -> Self {
        self.help = h.into_resettable().into_option();
        self
    }
}

fn main() {
    let a = Arg { long: None, help: None }.long("verbose").help("say more");
    println!("{:?} {:?}", a.long, a.help);
    let a = a.long(Some("quiet"));
    println!("{:?}", a.long);
    let a = a.long(None::<&'static str>);
    println!("{:?}", a.long);
    let s = <&'static str as IntoResettable<Str>>::into_resettable("path").into_option();
    let t = <&'static str as IntoResettable<String>>::into_resettable("path").into_option();
    println!("{:?} {:?}", s, t);
}
