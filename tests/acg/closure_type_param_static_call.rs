#[derive(Clone, Debug)]
pub struct PV { name: &'static str, hide: bool }
impl PV {
    fn get_name(&self) -> &str { self.name }
    fn is_hide_set(&self) -> bool { self.hide }
    fn matches(&self, v: &str, ic: bool) -> bool { if ic { self.name.eq_ignore_ascii_case(v) } else { self.name == v } }
}
pub trait ValueEnum: Sized + Clone {
    fn value_variants<'a>() -> &'a [Self];
    fn to_possible_value(&self) -> Option<PV>;
}
macro_rules! ok {
    ($e:expr) => { match $e { Ok(v) => v, Err(e) => return Err(e) } };
}
struct EnumParser<E>(std::marker::PhantomData<E>);
impl<E: ValueEnum> EnumParser<E> {
    fn parse(&self, value: &str, ignore_case: bool) -> Result<E, String> {
        let possible_vals = || {
            E::value_variants()
                .iter()
                .filter_map(|v| v.to_possible_value())
                .filter(|v| !v.is_hide_set())
                .map(|v| v.get_name().to_owned())
                .collect::<Vec<_>>()
        };
        let value = ok!(E::value_variants()
            .iter()
            .find(|v| {
                v.to_possible_value()
                    .expect("x")
                    .matches(value, ignore_case)
            })
            .ok_or_else(|| {
                format!("invalid {value}: {:?}", &possible_vals())
            }))
            .clone();
        Ok(value)
    }
}
#[derive(Clone, Copy, Debug)]
enum Format { Text, Json }
impl ValueEnum for Format {
    fn value_variants<'a>() -> &'a [Self] { &[Self::Text, Self::Json] }
    fn to_possible_value(&self) -> Option<PV> { Some(match self { Self::Text => PV { name: "text", hide: false }, Self::Json => PV { name: "json", hide: false } }) }
}
fn main() {
    let p = EnumParser::<Format>(std::marker::PhantomData);
    println!("{:?}", p.parse("JSON", true));
    println!("{:?}", p.parse("xml", false));
}
