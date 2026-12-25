trait Default {
    fn default() -> Self;
}
impl Default for Props {
    fn default() -> Self {
        Props { n: 15 }
    }
}
struct Props {
    n: usize,
}
struct Figure {
    axes: Option<Props>,
}
impl Figure {
    fn configure<F>(&mut self, configure: F) -> &mut Figure
    where
        F: FnOnce(&mut Props) -> &mut Props,
    {
        if self.axes.is_some() {
            configure(self.axes.as_mut().unwrap());
        } else {
            let mut properties = Default::default();
            configure(&mut properties);
            self.axes = Some(properties);
        }
        self
    }
}
fn main() {
    let mut f = Figure { axes: None };
    f.configure(|p| {
        p.n += 27;
        p
    });
    println!("{}", f.axes.unwrap().n);
}
