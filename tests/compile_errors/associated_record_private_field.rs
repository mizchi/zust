mod storage {
    pub struct Record {
        pub tag: u8,
        secret: u8,
    }
}

trait Make {
    type Output;
    fn make() -> Self::Output;
}

struct Factory;

impl Make for Factory {
    type Output = storage::Record;

    fn make() -> Self::Output {
        Self::Output { tag: 1, secret: 2 }
    }
}

fn main() {
    let record = Factory::make();
    assert_eq!(record.tag, 1);
}
