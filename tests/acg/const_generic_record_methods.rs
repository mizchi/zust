#[repr(u8)]
#[derive(Clone, Copy)]
enum Octet {
    Zero = 0,
    Upper = b'A',
    Digit = b'7',
    Lower = b'a',
}

struct Packed(u32);

impl Packed {
    const fn from_input<const N: usize>(src: &[Octet; N]) -> Self {
        let mut bytes = [0u8; 4];
        let mut i = 0;
        while i < N {
            bytes[i] = src[i] as u8;
            i += 1;
        }
        Self(u32::from_be_bytes(bytes))
    }

    const fn has_prefix(&self) -> bool {
        self.0 == 0x41_37_00_00
    }

    const fn with_lower_prefix(&self) -> [Octet; 4] {
        let bytes = (self.0 | 0x20_00_00_00).to_be_bytes();
        unsafe { *(&bytes as *const [u8; 4] as *const [Octet; 4]) }
    }
}

struct Bytes<const N: usize> {
    inner: [Octet; N],
}

impl<const N: usize> Bytes<N> {
    const fn as_bytes(&self) -> &[u8; N] {
        unsafe { &*(self.inner.as_ptr() as *const [u8; N]) }
    }

    const fn has_prefix(&self) -> bool {
        N == 2 && Packed::from_input(&self.inner).has_prefix()
    }

    const fn convert(mut self) -> Self {
        let adjusted = Packed::from_input(&self.inner).with_lower_prefix();
        let mut i = 0;
        while i < N {
            self.inner[i] = adjusted[i];
            i += 1;
        }
        self
    }
}

enum Input {
    Record(Bytes<2>),
}

enum Output {
    Record(Bytes<2>),
    Empty,
}

const fn input() -> Input {
    Input::Record(Bytes { inner: [Octet::Upper, Octet::Digit] })
}

static PACKED: Packed = Packed::from_input(&[Octet::Upper, Octet::Digit]);

const ORIGINAL: Bytes<2> = Bytes { inner: [Octet::Upper, Octet::Digit] };
const ALIAS: Bytes<2> = ORIGINAL;
static CONVERTED: Bytes<2> = ALIAS.convert();

static RESULT: Output = match input() {
    Input::Record(value) if value.has_prefix() && value.as_bytes()[0].is_ascii_alphabetic() => {
        Output::Record(value.convert())
    }
    _ => Output::Empty,
};

fn main() {
    println!("{:?}", CONVERTED.as_bytes());
    match &RESULT {
        Output::Record(record) => println!("{:?} {}", record.as_bytes(), PACKED.has_prefix()),
        Output::Empty => println!("empty"),
    }
}
