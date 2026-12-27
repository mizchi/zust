trait Accumulator {
    fn push(&mut self, byte: u8);
}

impl Accumulator for Vec<u8> {
    fn push(&mut self, byte: u8) {
        self.push(byte);
    }
}

struct WriteError;

fn apply<F>(output: &mut dyn Accumulator, writer: F) -> Result<(), WriteError>
where
    F: Fn(&mut dyn Accumulator) -> Result<(), WriteError>,
{
    writer(output)
}

fn write_all(writer: &dyn Fn(&mut dyn Accumulator) -> Result<(), WriteError>) -> Vec<u8> {
    let mut out = Vec::new();
    assert!(apply(&mut out, writer).is_ok());
    assert!(apply(&mut out, writer).is_ok());
    out
}

struct Entry(u32);

fn visit(items: &[Entry], f: &mut dyn FnMut(&Entry)) {
    items.iter().for_each(f);
}

fn visit_all<I: Iterator, F: FnMut(I::Item)>(items: I, mut f: F) {
    for item in items {
        f(item);
    }
}

fn visit_generic(items: &[Entry], f: &mut dyn FnMut(&Entry)) {
    visit_all(items.iter(), f);
}

fn main() {
    let items = [Entry(10), Entry(20)];
    let mut total = 0;
    visit(&items, &mut |x| total += x.0);
    visit_generic(&items, &mut |x| total += x.0);
    assert_eq!(total, 60);

    let writer = |out: &mut dyn Accumulator| {
        out.push(41);
        Ok(())
    };
    let output = write_all(&writer);
    assert_eq!(output.as_slice(), &[41, 41]);
}
