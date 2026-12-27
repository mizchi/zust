struct EmptyMarker;
trait Component<P, M = ()>: Clone + 'static {
    fn id(&self) -> usize;
    fn render(&self, props: P) -> u32;
}
impl<F, P> Component<P> for F
where
    F: Fn(P) -> u32 + Clone + 'static,
{
    fn id(&self) -> usize {
        1
    }
    fn render(&self, props: P) -> u32 {
        self(props)
    }
}
impl<F> Component<(), EmptyMarker> for F
where
    F: Fn() -> u32 + Clone + 'static,
{
    fn id(&self) -> usize {
        2
    }
    fn render(&self, _: ()) -> u32 {
        self()
    }
}
fn build<P: Clone + 'static, M: 'static>(root: impl Component<P, M>, p: P) -> usize {
    let id = root.id();
    let value = root.render(p);
    id * 100 + value as usize
}
fn zero() -> u32 {
    42
}
fn one(x: u8) -> u32 {
    x as u32
}
fn unit(_: ()) -> u32 {
    9
}
fn main() {
    println!(
        "{} {} {}",
        build(zero, ()),
        build(one, 7u8),
        build(unit, ())
    );
}
