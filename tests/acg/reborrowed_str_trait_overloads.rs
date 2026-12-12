trait Offset<Start = Self> {
    fn offset_from(&self, start: &Start) -> usize;
}

struct Checkpoint(usize);

impl Offset for &str {
    fn offset_from(&self, start: &Self) -> usize {
        start.len() - self.len()
    }
}

impl Offset<Checkpoint> for &str {
    fn offset_from(&self, start: &Checkpoint) -> usize {
        start.0
    }
}

fn offsets(current: &mut &str, original: &str, checkpoint: &Checkpoint) -> (usize, usize) {
    (current.offset_from(&original), current.offset_from(checkpoint))
}

fn main() {
    let mut remaining = "end";
    let result = offsets(&mut remaining, "startend", &Checkpoint(7));
    assert_eq!(result, (5, 7));
}
