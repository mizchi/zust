struct Buffer(u8);
struct OtherBuffer(u8);

type Ref<'a, T> = &'a T;
type Stream<'a, T = Buffer> = Ref<'a, T>;

trait Parse<'a> {
    fn parse(self) -> u8;
}

impl<'a> Parse<'a> for Stream<'a> {
    fn parse(self) -> u8 {
        self.0
    }
}

impl<'a> Parse<'a> for Buffer {
    fn parse(self) -> u8 {
        self.0 + 1
    }
}

impl<'a> Parse<'a> for Stream<'a, OtherBuffer> {
    fn parse(self) -> u8 {
        self.0 + 2
    }
}

fn read<'a, T: Parse<'a>>(value: T) -> u8 {
    value.parse()
}

fn main() {
    let stream: Stream<'_> = &Buffer(7);
    let other: Stream<'_, OtherBuffer> = &OtherBuffer(13);
    println!(
        "{} {} {} {}",
        stream.parse(),
        read(stream),
        Buffer(9).parse(),
        other.parse()
    );
}
