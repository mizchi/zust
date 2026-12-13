trait Visitor {
    fn visit(&self, output: &mut Vec<u8>, context: &[u8]) -> Result<(), ()>;
}

trait Factory: Send + Sync {
    fn create(&self, input: &[u8]) -> Box<dyn Visitor>;
}

struct Token(u8);

impl Visitor for Token {
    fn visit(&self, output: &mut Vec<u8>, context: &[u8]) -> Result<(), ()> {
        output.push(self.0 + context.len() as u8);
        Ok(())
    }
}

struct Store;

impl Factory for Store {
    fn create(&self, input: &[u8]) -> Box<dyn Visitor> {
        Box::new(Token(input[0]))
    }
}

fn output(factory: &dyn Factory, value: u128) -> Vec<u8> {
    let mut output = Vec::new();
    let visitor = factory.create(&value.to_le_bytes());
    visitor.visit(&mut output, &[]).unwrap();
    output
}

fn main() {
    assert_eq!(output(&Store, 42), [42]);
}
