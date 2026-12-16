trait Encoder<I> {
    type Error;
    fn encode(&mut self, item: I) -> Result<(), Self::Error>;
}

trait Writer<I> {
    type Error;
    fn write(&mut self, item: I) -> Result<(), Self::Error>;
}

struct Framed<T>(T);

impl<I, T: Encoder<I>> Writer<I> for Framed<T> {
    type Error = T::Error;

    fn write(&mut self, item: I) -> Result<(), Self::Error> {
        self.0.encode(item)
    }
}

struct Job<'a, S: ?Sized, I> {
    writer: &'a mut S,
    item: I,
}

fn assert_job<T, R>(value: R) -> R {
    value
}

trait WriterExt<I>: Writer<I> {
    fn send(&mut self, item: I) -> Job<'_, Self, I> {
        assert_job::<Result<(), Self::Error>, _>(Job { writer: self, item })
    }

    fn send_now(&mut self, item: I) -> Result<(), Self::Error> {
        self.write(item)
    }
}

impl<T: ?Sized, I> WriterExt<I> for T where T: Writer<I> {}

struct Codec;

impl Encoder<u8> for Codec {
    type Error = u16;

    fn encode(&mut self, item: u8) -> Result<(), u16> {
        Err(u16::from(item) + 1)
    }
}

impl Encoder<u16> for Codec {
    type Error = u32;

    fn encode(&mut self, item: u16) -> Result<(), u32> {
        Err(u32::from(item) + 2)
    }
}

fn main() {
    let mut framed = Framed(Codec);
    let first = framed.send(3u8);
    let first: Result<(), u16> = first.writer.write(first.item);
    let second = framed.send(3u16);
    let second: Result<(), u32> = second.writer.write(second.item);
    let immediate: Result<(), u32> = framed.send_now(4u16);
    println!("{first:?} {second:?} {immediate:?}");
}
