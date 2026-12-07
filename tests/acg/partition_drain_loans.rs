#[derive(Debug)]
struct Binding<'a>(&'a str);
struct Variant<'a> { bindings: Vec<Binding<'a>> }
impl<'a> Variant<'a> {
    fn drain_filter<F>(&mut self, mut f: F) -> Self
    where F: FnMut(&Binding<'_>) -> bool {
        let (other, keep) = self.bindings.drain(..).partition(&mut f);
        self.bindings = keep;
        Variant { bindings: other }
    }
}
fn main() {
    let mut variant = Variant { bindings: vec![Binding("mouse"), Binding("rat"), Binding("rabbit")] };
    let hits = variant.drain_filter(|binding| binding.0.starts_with('r'));
    println!("{:?} {:?}", variant.bindings, hits.bindings);
}
