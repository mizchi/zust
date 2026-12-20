// Statics of generic const fns that build an `Option` in a byte loop and `expect` it (jiff's `SmallStr<N>` and
// `ArrayStr<N>`): through a type alias in a function's static, a match on the `Option` in a static slice of
// tuples, and the `Option` itself as a static
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrayStr<const N: usize> { len: u8, bytes: [u8; N] }
impl<const N: usize> ArrayStr<N> {
    pub const fn new(s: &str) -> Option<ArrayStr<N>> {
        let len = s.len();
        if len > N || N > u8::MAX as usize {
            return None;
        }
        let mut bytes = [0; N];
        let mut i = 0;
        while i < s.as_bytes().len() {
            bytes[i] = s.as_bytes()[i];
            i += 1;
        }
        Some(ArrayStr { len: len as u8, bytes })
    }
    pub fn as_str(&self) -> &str { core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap() }
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum SmallStrKind<const N: usize> { Array(ArrayStr<N>), Static(&'static str), Heap(Box<str>) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmallStr<const N: usize> { kind: SmallStrKind<N> }
impl<const N: usize> SmallStr<N> {
    pub const fn array(s: &str) -> SmallStr<N> {
        let astr = ArrayStr::new(s).expect("string too big");
        let kind = SmallStrKind::Array(astr);
        SmallStr { kind }
    }
    pub const fn statik(s: &'static str) -> SmallStr<N> { SmallStr { kind: SmallStrKind::Static(s) } }
    pub fn as_str(&self) -> &str {
        match self.kind { SmallStrKind::Array(ref a) => a.as_str(), SmallStrKind::Static(s) => s, SmallStrKind::Heap(ref s) => s }
    }
}
const fn country(code: &str) -> ArrayStr<2> { match ArrayStr::new(code) { Some(country) => country, None => panic!("invalid country code") } }
#[derive(Debug)] struct Loc { country: ArrayStr<2>, latitude: f64, longitude: f64 }
static M: &[(&str, Loc)] = &[
    ("Africa/Abidjan", Loc { country: country("CI"), latitude: 5.316666666666666, longitude: -4.033333333333333 }),
    ("Africa/Accra", Loc { country: country("GH"), latitude: 5.55, longitude: -0.2166666666666667 }),
];
// (a panic in a `let` of an arm the match does not pick does not run, in a block of the arm too)
const fn country_checked(code: &str) -> ArrayStr<2> {
    match ArrayStr::new(code) {
        Some(country) => country,
        None => { let _unused: () = panic!("invalid country code"); ArrayStr { len: 0, bytes: [0; 2] } }
    }
}
const fn country_nested(code: &str) -> ArrayStr<2> {
    match ArrayStr::new(code) {
        Some(country) => country,
        None => { let len = { let _unused: () = panic!("invalid country code"); 0 }; ArrayStr { len, bytes: [0; 2] } }
    }
}
// (and one within a `let`'s initializer, which may run whether the binding is read or not: still only in its arm)
const fn country_within(code: &str) -> ArrayStr<2> {
    match ArrayStr::new(code) {
        Some(country) => country,
        None => { let _unused: [(); 1] = [panic!("invalid country code")]; ArrayStr { len: 0, bytes: [0; 2] } }
    }
}
enum Kind { Good, Bad }
const fn pick(kind: Kind) -> &'static u8 {
    match kind {
        Kind::Good => &7,
        Kind::Bad => { let _unused: [(); 1] = [panic!("boom")]; &8 }
    }
}
static CHECKED: ArrayStr<2> = country_checked("CI");
static NESTED: ArrayStr<2> = country_nested("GH");
static WITHIN: ArrayStr<2> = country_within("CI");
static PICKED: &u8 = pick(Kind::Good);
static A: Option<ArrayStr<8>> = ArrayStr::new("UTC");
static TOO_BIG: Option<ArrayStr<2>> = ArrayStr::new("UTC");
const MAX: usize = 30;
pub type Abbreviation = SmallStr<MAX>;
fn info() -> Abbreviation {
    static UTC: Abbreviation = Abbreviation::array("UTC");
    UTC.clone()
}
static ST: Abbreviation = Abbreviation::statik("LMT");
// (a message from a const fn call is evaluated too, though the `Some` does not show it)
const fn expect_message() -> &'static str { "never shown" }
static FROM_CALL: ArrayStr<4> = ArrayStr::new("abc").expect(expect_message());
fn main() {
    let a = info();
    println!("{} {} {:?}", a.as_str(), ST.as_str(), a == Abbreviation::array("UTC"));
    for (n, l) in M {
        println!("{} {} {} {}", n, l.country.as_str(), l.latitude, l.longitude);
    }
    println!("{:?} {:?}", A, TOO_BIG);
    println!("{} {} {} {} {}", FROM_CALL.as_str(), CHECKED.as_str(), NESTED.as_str(), WITHIN.as_str(), PICKED);
}
