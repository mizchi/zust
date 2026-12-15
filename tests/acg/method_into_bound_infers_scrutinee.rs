trait Buffer {
    fn size(&self) -> usize;
}

struct Encoded<B> {
    chunk: Option<B>,
}
impl<B: Buffer> Buffer for Encoded<B> {
    fn size(&self) -> usize {
        self.chunk.as_ref().map(|chunk| chunk.size()).unwrap_or(0)
    }
}
impl Buffer for String {
    fn size(&self) -> usize { self.len() }
}

impl<B: Buffer> From<B> for Encoded<B> {
    fn from(chunk: B) -> Self { Self { chunk: Some(chunk) } }
}

struct Sender<A> {
    queued: Vec<A>,
}

impl<A> Sender<A> {
    fn buffer<BB: Buffer + Into<A>>(&mut self, item: BB) {
        assert_eq!(item.size(), 0);
        self.queued.push(item.into());
    }
}

struct Encoder;
impl Encoder {
    fn trailer<B>(&self) -> Option<Encoded<B>> {
        Some(Encoded { chunk: None })
    }

    fn end<B>(&self) -> Result<Option<Encoded<B>>, ()> {
        Ok(Some(Encoded { chunk: None }))
    }
}

struct Conn<B> {
    io: Sender<Encoded<B>>,
    encoder: Encoder,
}

impl<B: Buffer> Conn<B> {
    fn write_trailer(&mut self) {
        if let Some(trailer) = self.encoder.trailer() {
            self.io.buffer(trailer);
        }
    }

    fn end(&mut self) -> Result<(), ()> {
        match self.encoder.end() {
            Ok(end) => {
                if let Some(end) = end {
                    self.io.buffer(end);
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

fn main() {
    let mut conn = Conn::<String> { io: Sender { queued: Vec::new() }, encoder: Encoder };
    assert!(conn.end().is_ok());
    conn.write_trailer();
    assert_eq!(conn.io.queued.len(), 2);
}
