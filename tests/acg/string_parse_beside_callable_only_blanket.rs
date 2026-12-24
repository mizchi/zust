use std::str::FromStr;
#[derive(Debug)]
struct T(String);
impl FromStr for T {
    type Err = ();
    fn from_str(s: &str) -> Result<T, ()> {
        Ok(T(s.to_string()))
    }
}
trait Cb {
    fn add_attributes(&self, _name: &str) -> Vec<String> {
        vec![]
    }
}
struct A;
impl Cb for A {
    fn add_attributes(&self, name: &str) -> Vec<String> {
        vec![name.to_string(), "z".to_string()]
    }
}
struct O {
    cbs: Vec<Box<dyn Cb>>,
}
impl O {
    fn all_callbacks<X>(&self, f: impl Fn(&dyn Cb) -> Vec<X>) -> Vec<X> {
        self.cbs.iter().flat_map(|cb| f(cb.as_ref())).collect()
    }
}
mod attributes {
    pub fn repr(w: &str) -> super::T {
        super::T(w.to_string())
    }
}
fn main() {
    let o = O { cbs: vec![Box::new(A)] };
    let name = "n".to_string();
    let mut attributes = vec![attributes::repr("transparent")];
    let custom_attributes = o.all_callbacks(|cb| cb.add_attributes(&name));
    attributes.extend(custom_attributes.iter().map(|s| s.parse().unwrap()));
    println!("{:?}", attributes);
}
pub trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> Result<(I, O), E>;
}
impl<'a, I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(I) -> Result<(I, O), E> + 'a,
{
    fn parse(&mut self, i: I) -> Result<(I, O), E> {
        self(i)
    }
}
