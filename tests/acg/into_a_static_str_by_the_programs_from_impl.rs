// `x.into()` by the program's `From<P> for &'static str`, an impl for a reference: proptest's `args.into()` of its
// StringParam where the strategy, a `&'static str`, is expected. Of two such impls the one the receiver fits
pub struct StringParam(&'static str);

impl From<StringParam> for &'static str {
    fn from(x: StringParam) -> Self {
        x.0
    }
}

pub struct Code(u8);

impl From<Code> for &'static str {
    fn from(c: Code) -> Self {
        if c.0 == 0 { "zero" } else { "other" }
    }
}

trait Arbitrary {
    type Parameters;
    type Strategy;
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy;
}

impl Arbitrary for String {
    type Parameters = StringParam;
    type Strategy = &'static str;
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy {
        args.into()
    }
}

fn direct(p: StringParam) -> &'static str {
    p.into()
}

fn main() {
    let s: &'static str = StringParam("abc").into();
    let z: &str = Code(0).into();
    println!("{} {} {} {}", s, direct(StringParam("de")), <String as Arbitrary>::arbitrary_with(StringParam("[a-z]*")), z);
    println!("{}", <&str>::from(Code(5)));
}
