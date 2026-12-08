// A parameter only another one's bound names, from the caller's where clause on the same type (tracing-subscriber's
// `layer_has_plf(&layer)` / `layer_is_none` in `impl<L: Layer<S>, S> Layered<L, S>`), and a trait default method's
// trait parameter from it (`layer.kind()`)
trait Subscriber { fn name(&self) -> &'static str; }
trait Layer<S: Subscriber> {
    fn on(&self, s: &S) -> String;
    fn kind(&self) -> Option<u8> { Some(std::mem::size_of::<S>() as u8) }
}
struct Reg;
impl Subscriber for Reg { fn name(&self) -> &'static str { "reg" } }
struct Fmt;
impl<S: Subscriber> Layer<S> for Fmt { fn on(&self, s: &S) -> String { format!("fmt:{}", s.name()) } }
impl<S: Subscriber> Layer<S> for Option<Fmt> {
    fn on(&self, s: &S) -> String { format!("opt:{}", s.name()) }
    fn kind(&self) -> Option<u8> { None }
}
fn layer_is_none<L, S>(layer: &L) -> bool where L: Layer<S>, S: Subscriber { layer.kind().is_none() }
struct Layered<L, S> { layer: L, inner: S, flag: bool }
impl<L, S> Layered<L, S> where L: Layer<S>, S: Subscriber {
    fn new(layer: L, inner: S) -> Self {
        let flag = layer_is_none(&layer);
        Layered { layer, inner, flag }
    }
    fn run(&self) -> String { format!("{} {}", self.layer.on(&self.inner), self.flag) }
}
fn main() {
    println!("{}", Layered::new(Fmt, Reg).run());
    println!("{}", Layered::new(Some(Fmt), Reg).run());
}
