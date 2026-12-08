struct Atom(u8);
struct Stream(Vec<Atom>);
struct Output(u8);

fn add(output: &mut u8, value: Atom) {
    *output += value.0;
}

impl Extend<Atom> for Output {
    fn extend<I: IntoIterator<Item = Atom>>(&mut self, tokens: I) {
        tokens.into_iter().for_each(|token| add(&mut self.0, token));
    }
}

impl Extend<Stream> for Output {
    fn extend<I: IntoIterator<Item = Stream>>(&mut self, streams: I) {
        for stream in streams {
            for atom in stream.0 {
                self.0 += atom.0 * 2;
            }
        }
    }
}

struct Wrapped<I>(I);
impl<I: Iterator<Item = T>, T> Iterator for Wrapped<I> {
    type Item = T;
    fn next(&mut self) -> Option<T> { self.0.next() }
}

fn main() {
    let mut output = Output(0);
    output.extend(Wrapped(vec![Atom(3), Atom(4)].into_iter()));
    output.extend(Wrapped(vec![Stream(vec![Atom(3), Atom(4)])].into_iter()));
    println!("{}", output.0);
}
