// A loan through a shared reference in a field (`self.nfa.patterns()` with `nfa: &'a Nfa`) does not conflict with a
// `&mut self` taken while it lives: nothing done to the field invalidates it (rustc's ignore_borrow; regex-automata's
// determinize / onepass)
struct Nfa {
    pats: Vec<u32>,
}
impl Nfa {
    fn patterns(&self) -> std::slice::Iter<'_, u32> {
        self.pats.iter()
    }
}
struct Det<'a> {
    nfa: &'a Nfa,
    out: Vec<u32>,
}
impl<'a> Det<'a> {
    fn add(&mut self, p: u32) {
        self.out.push(p);
    }
    fn run(&mut self) {
        for &p in self.nfa.patterns() {
            self.add(p);
        }
    }
}
fn main() {
    let n = Nfa { pats: vec![1, 2] };
    let mut d = Det { nfa: &n, out: vec![] };
    d.run();
    println!("{:?}", d.out);
}
