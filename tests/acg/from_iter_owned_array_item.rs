struct Leaf(u8);
struct Stream(Vec<Leaf>);

fn push_leaf(output: &mut Vec<Leaf>, leaf: Leaf) {
    output.push(leaf);
}

impl FromIterator<Leaf> for Stream {
    fn from_iter<I: IntoIterator<Item = Leaf>>(leaves: I) -> Self {
        let mut output = Vec::new();
        for leaf in leaves {
            push_leaf(&mut output, leaf);
        }
        Stream(output)
    }
}

impl FromIterator<Stream> for Stream {
    fn from_iter<I: IntoIterator<Item = Stream>>(streams: I) -> Self {
        let mut output = Vec::new();
        for stream in streams {
            output.extend(stream.0);
        }
        Stream(output)
    }
}

fn main() {
    let leaves = Stream::from_iter([Leaf(5)]);
    assert_eq!(leaves.0[0].0, 5);

    let streams = Stream::from_iter([Stream(vec![Leaf(6)])]);
    assert_eq!(streams.0[0].0, 6);

    let qualified = <Stream as FromIterator<Stream>>::from_iter([Stream(vec![Leaf(7)])]);
    assert_eq!(qualified.0[0].0, 7);
}
