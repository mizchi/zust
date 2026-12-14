use std::sync::Arc;

enum Error {
    Missing(&'static str),
    Other(Arc<dyn std::error::Error + Send + Sync>),
}

struct Message<'a>(&'a mut u8);
struct Buffer([u8; 2]);
impl Buffer {
    fn bytes(&mut self) -> &mut [u8] { &mut self.0 }
    fn update(&mut self) { self.0[0] += 1; }
}

fn parse(buffer: &mut [u8]) -> Result<Option<Message<'_>>, Error> {
    match buffer[0] {
        0 => Err(Error::Missing("empty")),
        1 => Err(Error::Other(Arc::new(std::io::Error::other("invalid")))),
        _ => Ok(buffer.first_mut().map(Message)),
    }
}

fn consume(message: Message<'_>) {
    *message.0 += 1;
}

fn handle(buffer: &mut Buffer) -> Result<(), Error> {
    for _ in 0..2 {
        let result = parse(buffer.bytes());
        let Some(message) = (match result {
            Ok(value) => value,
            Err(error) => return Err(error),
        }) else { break };
        consume(message);
        buffer.update();
    }
    Ok(())
}

fn main() {
    let mut buffer = Buffer([2, 0]);
    assert!(handle(&mut buffer).is_ok());
    assert_eq!(buffer.0[0], 6);
}
