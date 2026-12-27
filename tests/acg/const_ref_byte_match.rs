// `&CONST` of a constant built by private const methods from a match on a byte string, used in other modules
mod pymethod {
    #[derive(Clone, Copy, Debug)] pub enum Mode { NotImplemented, Raise }
    #[derive(Clone, Copy, Debug)] pub enum Ty { Object, CompareOp, Int }
    #[derive(Debug)] pub struct StaticIdent(&'static str);
    impl StaticIdent { pub const fn new(s: &'static str) -> Self { Self(s) } }
    #[derive(Debug)] pub enum Conv { Fixed(&'static [Ty]), TpNew }
    pub struct Gen(pub fn(&u32) -> u32);
    pub enum RM { SelfV, Conv(Gen), Iter(StaticIdent, StaticIdent) }
    pub struct SlotDef { slot: StaticIdent, func_ty: StaticIdent, calling_convention: Conv, ret_ty: Ty, extract_error_mode: Mode, return_mode: Option<RM>, n: usize }
    pub const RICH: SlotDef = SlotDef::new("Py_tp_richcompare", "richcmpfunc").extract_error_mode(Mode::NotImplemented);
    pub const NEW: SlotDef = SlotDef::new("Py_tp_new", "newfunc");
    const HASH: SlotDef = SlotDef::new("Py_tp_hash", "hashfunc").conv(Gen(|x: &u32| *x + 1));
    const ITER: SlotDef = SlotDef::new("Py_tp_iter", "hashfunc").iter(StaticIdent::new("a"), StaticIdent::new("b")).with(1);
    const INP: SlotDef = SlotDef::inplace("inp");
    impl SlotDef {
        const fn with(mut self, count: usize) -> Self { self.n = count; self }
        const fn new(slot: &'static str, func_ty: &'static str) -> Self {
            let (calling_convention, ret_ty) = match func_ty.as_bytes() {
                b"newfunc" => (Conv::TpNew, Ty::Object),
                b"hashfunc" => (Conv::Fixed(&[]), Ty::Int),
                b"richcmpfunc" => (Conv::Fixed(&[Ty::Object, Ty::CompareOp]), Ty::Object),
                _ => panic!("don't know"),
            };
            SlotDef { slot: StaticIdent::new(slot), func_ty: StaticIdent::new(func_ty), calling_convention, ret_ty, extract_error_mode: Mode::Raise, return_mode: None, n: 0 }
        }
        const fn inplace(slot: &'static str) -> Self { SlotDef::new(slot, "hashfunc").extract_error_mode(Mode::NotImplemented).ret_self() }
        const fn conv(mut self, g: Gen) -> Self { self.return_mode = Some(RM::Conv(g)); self }
        const fn iter(mut self, a: StaticIdent, b: StaticIdent) -> Self { self.return_mode = Some(RM::Iter(a, b)); self }
        const fn extract_error_mode(mut self, extract_error_mode: Mode) -> Self { self.extract_error_mode = extract_error_mode; self }
        const fn ret_self(mut self) -> Self { self.return_mode = Some(RM::SelfV); self }
        pub fn show(&self) -> String {
            let r = match &self.return_mode { None => "none".to_string(), Some(RM::SelfV) => "self".into(), Some(RM::Conv(g)) => (g.0)(&41).to_string(), Some(RM::Iter(a, b)) => format!("{a:?}{b:?}") };
            format!("{:?} {:?} {:?} {:?} {:?} {} {}", self.slot, self.func_ty, self.calling_convention, self.ret_ty, self.extract_error_mode, r, self.n)
        }
    }
    pub enum Kind { Slot(&'static SlotDef), Other }
    impl Kind { pub fn parse(s: &str) -> Kind { match s { "r" => Kind::Slot(&RICH), "n" => Kind::Slot(&NEW), "h" => Kind::Slot(&HASH), "i" => Kind::Slot(&ITER), "p" => Kind::Slot(&INP), _ => Kind::Other } } }
}
mod other { use super::pymethod::*; pub fn g() -> &'static SlotDef { &RICH } pub fn h(x: &SlotDef) -> String { x.show() } }
use pymethod::*;
fn clobber(n: u32) -> u32 { let a = [n; 200]; a.iter().sum() }
struct D { s: &'static str, n: usize }
impl D {
    const fn new(s: &'static str, f: &'static str) -> D {
        let n = match f.as_bytes() { b"new" => 1, b"richcmp" | b"cmp" => 3, _ => 0 };
        D { s, n }
    }
}
const R: D = D::new("abc", "cmp");
const LEN: usize = R.n;
static K: D = D::new("abc", "new");
static KR: &D = &R;
const fn first(s: &[u8]) -> usize {
    match s { b"ab" => 1, [a, ..] if *a == b'z' => 0, [a, .., b] => *a as usize + *b as usize, [a, ..] => *a as usize, whole => whole.len() }
}
const PARTS: (usize, usize, usize, usize, usize) = (first(b"ab"), first(b"c"), first(b"zz"), first(b""), first(b"!-\""));
fn parts() -> &'static (usize, usize, usize, usize, usize) { &PARTS }
static LONE: usize = first(b"d");
fn main() {
    let a = [0u8; LEN];
    println!("{} {} {} {} {} {} {:?} {}", a.len(), R.s, K.s, K.n, KR.s, KR.n, parts(), LONE);
    let ks: Vec<Kind> = ["r", "n", "h", "i", "p", "z"].iter().map(|s| Kind::parse(s)).collect();
    println!("{}", other::h(&RICH)); println!("{}", other::h(other::g()));
    for k in &ks { match k { Kind::Slot(s) => println!("{}", s.show()), Kind::Other => println!("other") } }
}
