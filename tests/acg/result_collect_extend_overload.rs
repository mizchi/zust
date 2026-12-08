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

fn collect_atoms<I: IntoIterator<Item = Atom>>(atoms: I) -> Output {
    let mut output = Output(0);
    output.extend(atoms);
    output
}

fn collect_streams<I: IntoIterator<Item = Stream>>(streams: I) -> Output {
    let mut output = Output(0);
    output.extend(streams);
    output
}

impl FromIterator<Stream> for Output {
    fn from_iter<I: IntoIterator<Item = Stream>>(streams: I) -> Self {
        let mut output = Output(0);
        output.extend(streams);
        output
    }
}

fn collect_result(values: Vec<u8>) -> Result<Output, u8> {
    values.into_iter().map(|value| {
        if value == 7 { Err(value) } else { Ok(Stream(vec![Atom(value)])) }
    }).collect()
}

fn main() {
    println!("{} {}", collect_atoms(vec![Atom(3), Atom(4)]).0,
        collect_streams(vec![Stream(vec![Atom(3), Atom(4)])]).0);
    match collect_result(vec![4, 5]) {
        Ok(output) => println!("stream {}", output.0),
        Err(error) => panic!("stream failed: {error}"),
    }
    println!("err {}", collect_result(vec![7]).err().unwrap());
}
