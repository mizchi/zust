struct Fragment {
    start: Option<usize>,
    source: String,
}

impl Fragment {
    fn byte_at(&self, index: usize) -> u8 {
        self.source.as_bytes()[index]
    }

    fn tail(&self, index: usize) -> &str {
        &self.source[index..]
    }

    fn text(&self) -> Option<&str> {
        self.start.map(|start| {
            debug_assert!(self.byte_at(start) == b'#');
            assert!(self.byte_at(start + 1) != b'#');
            self.tail(start + 1)
        })
    }
}

fn main() {
    let present = Fragment { start: Some(1), source: "a#bc".to_owned() };
    let absent = Fragment { start: None, source: "abc".to_owned() };
    println!("{:?} {:?}", present.text(), absent.text());
}
