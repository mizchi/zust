// Two traits with a method of one name, each with a blanket impl: `impl<F: Fn(&str) -> Result<T, E>> Typed for F`
// and `impl<T, P: Typed<Value = T>> AnyP for P` (clap_builder's TypedValueParser / AnyValueParser).
// - a `Box<dyn AnyP>` is no Typed: the Fn bound of the first does not hold of it, so `p.parse_ref(..)` is the
//   trait object's method
// - the second's T, for a fn pointer, is what the first gives as its Value (only the binding says it)
// - in the first's default method and in a generic fn bounded by it, `self.parse_ref(..)` of a fn pointer is the
//   first's, as the bound says
trait Typed: Clone + 'static {
    type Value: Clone;
    fn parse_ref(&self, s: &str) -> Result<Self::Value, String>;
    fn parse_ref_(&self, s: &str, _n: u32) -> Result<Self::Value, String> {
        self.parse_ref(s)
    }
}

struct Any(String);

trait AnyP {
    fn parse_ref(&self, s: &str) -> Result<Any, String>;
    fn parse_ref_(&self, s: &str, n: u32) -> Result<Any, String>;
}

impl<T: std::fmt::Debug + Clone + 'static, P: Typed<Value = T>> AnyP for P {
    fn parse_ref(&self, s: &str) -> Result<Any, String> {
        let v = Typed::parse_ref(self, s)?;
        Ok(Any(format!("{:?}", v)))
    }
    fn parse_ref_(&self, s: &str, n: u32) -> Result<Any, String> {
        let v = Typed::parse_ref_(self, s, n)?;
        Ok(Any(format!("{:?}/{}", v, n)))
    }
}

impl<F, T, E> Typed for F
where
    F: Fn(&str) -> Result<T, E> + Clone + 'static,
    E: ToString,
    T: Clone,
{
    type Value = T;
    fn parse_ref(&self, s: &str) -> Result<T, String> {
        (self)(s).map_err(|e| e.to_string())
    }
}

#[derive(Clone)]
struct Flag;

impl Typed for Flag {
    type Value = bool;
    fn parse_ref(&self, s: &str) -> Result<bool, String> {
        Ok(s == "yes")
    }
}

fn num(s: &str) -> Result<u8, std::num::ParseIntError> {
    s.parse()
}

fn via<P: Typed>(p: &P, s: &str) -> Result<P::Value, String> {
    p.parse_ref(s)
}

fn main() {
    let f = num as fn(&str) -> Result<u8, std::num::ParseIntError>;
    let ps: Vec<Box<dyn AnyP>> = vec![Box::new(Flag), Box::new(f)];
    for p in &ps {
        println!("{:?}", p.parse_ref("yes").map(|a| a.0));
        println!("{:?}", p.parse_ref_("12", 3).map(|a| a.0));
    }
    println!("{:?}", Typed::parse_ref_(&Flag, "no", 1).map(|b| !b));
    println!("{:?}", via(&f, "200").map(|n| n + 1));
    println!("{:?}", via(&Flag, "yes"));
    println!("{:?}", AnyP::parse_ref(&f, "7").map(|a| a.0));
}
