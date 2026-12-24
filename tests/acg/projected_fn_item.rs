trait Source {
    type Item;
    fn get(self) -> Self::Item;
}

struct Input(u32);
impl Source for Input {
    type Item = u32;
    fn get(self) -> u32 { self.0 }
}

struct Map<S, F>(S, F);
impl<S, F, A, B> Source for Map<S, F>
where S: Source<Item = A>, F: FnOnce(A) -> B {
    type Item = B;
    fn get(self) -> B { (self.1)(self.0.get()) }
}

fn map<S: Source, F: FnOnce(S::Item) -> B, B>(s: S, f: F) -> Map<S, F> {
    Map(s, f)
}

fn apply<S: Source, F: Source>(s: S, f: F) -> S::Item
where F::Item: FnOnce(S::Item, u8) -> S::Item {
    f.get()(s.get(), 1)
}

fn first<A, B>(x: A, _: B) -> A { x }
fn main() {
    let answer = apply(Input(42), map(Input(0), |_| first));
    println!("{}", answer);
}
