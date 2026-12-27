#[derive(Clone)]
struct Props;
struct EmptyBuilder;
struct Builder;
impl EmptyBuilder {
    fn done(self) -> u32 {
        7
    }
}
impl Builder {
    fn fallback(self) -> u32 {
        42
    }
}
trait Properties: Clone + Sized + 'static {
    type Builder;
    fn builder() -> Self::Builder;
}
impl Properties for () {
    type Builder = EmptyBuilder;
    fn builder() -> Self::Builder {
        EmptyBuilder
    }
}
impl Properties for Props {
    type Builder = Builder;
    fn builder() -> Self::Builder {
        Builder
    }
}
type Element = u32;
trait ComponentFunction<P, M = ()>: Clone + 'static {
    fn build(&self, p: P) -> Element;
}
impl<F, P> ComponentFunction<P> for F
where
    F: Fn(P) -> Element + Clone + 'static,
{
    fn build(&self, p: P) -> Element {
        self(p)
    }
}
struct EmptyMarker;
impl<F> ComponentFunction<(), EmptyMarker> for F
where
    F: Fn() -> Element + Clone + 'static,
{
    fn build(&self, _p: ()) -> Element {
        self()
    }
}
fn to_builder<P, M>(_: impl ComponentFunction<P, M>) -> <P as Properties>::Builder
where
    P: Properties,
{
    P::builder()
}
fn comp(_: Props) -> Element {
    10
}
fn empty() -> Element {
    12
}
fn main() {
    println!(
        "{} {} {}",
        to_builder(comp).fallback(),
        to_builder(empty).done(),
        to_builder(|p: Props| comp(p)).fallback()
    );
}
