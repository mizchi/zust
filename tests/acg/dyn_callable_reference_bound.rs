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

fn main() {
    let writer = |out: &mut dyn Accumulator| {
        out.push(41);
        Ok(())
    };
    let output = write_all(&writer);
    assert_eq!(output.as_slice(), &[41, 41]);
}
