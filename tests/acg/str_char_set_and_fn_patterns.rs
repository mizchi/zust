// str methods with a char set or a function of a char as the pattern, as rayon's Pattern impls call them
trait Pattern {
    fn find_in(&self, s: &str) -> Option<usize>;
    fn rfind_in(&self, s: &str) -> Option<usize>;
    fn pieces<'a>(&self, s: &'a str) -> Vec<&'a str>;
    fn found<'a>(&self, s: &'a str) -> Vec<(usize, &'a str)>;
    fn count(&self, s: &str) -> usize;
}
macro_rules! impl_pattern {
    (&$self:ident => $pattern:expr) => {
        fn find_in(&$self, s: &str) -> Option<usize> { s.find($pattern) }
        fn rfind_in(&$self, s: &str) -> Option<usize> { s.rfind($pattern) }
        fn pieces<'a>(&$self, s: &'a str) -> Vec<&'a str> { s.split_inclusive($pattern).collect() }
        fn found<'a>(&$self, s: &'a str) -> Vec<(usize, &'a str)> { s.match_indices($pattern).collect() }
        fn count(&$self, s: &str) -> usize { s.matches($pattern).count() }
    };
}
impl Pattern for char { impl_pattern!(&self => *self); }
impl Pattern for &[char] { impl_pattern!(&self => *self); }
impl<const N: usize> Pattern for [char; N] { impl_pattern!(&self => *self); }
impl<const N: usize> Pattern for &[char; N] { impl_pattern!(&self => *self); }
impl<FN: Fn(char) -> bool> Pattern for FN { impl_pattern!(&self => self); }
fn show<P: Pattern>(p: P, s: &str) {
    println!("{:?} {:?} {:?} {:?} {}", p.find_in(s), p.rfind_in(s), p.pieces(s), p.found(s), p.count(s));
}
fn main() {
    let s = "añb,c;dé,";
    show(',', s);
    show(&[',', ';'][..], s);
    show([',', 'é'], s);
    show(&[';'], s);
    show(|c: char| !c.is_ascii(), s);
    println!("{:?} {:?}", "a\nb\n".split_inclusive('\n').collect::<Vec<_>>(), "x::y::".split_inclusive("::").collect::<Vec<_>>());
    println!("{} {:?}", "abc".contains(&['z', 'c'][..]), "a-b_c".rsplit_once(|c: char| c == '-' || c == '_'));
    println!("{:?}", "a-b_c".rsplit(|c: char| c == '-' || c == '_').collect::<Vec<_>>());
}
