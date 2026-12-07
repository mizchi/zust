struct Record {
    value: u8,
}

impl Record {
    const fn bytes(&self) -> [u8; 1] {
        [self.value]
    }
}

static VIEW: [u8; 1] = Record { value: 42 }.bytes();

fn main() {
    println!("{}", VIEW[0]);
}
