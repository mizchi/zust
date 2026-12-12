struct ReadFailure;

trait WithReadFailure<T> {
    fn with_read_failure(self) -> Result<T, ReadFailure>;
}

impl<T> WithReadFailure<T> for Result<T, ()> {
    fn with_read_failure(self) -> Result<T, ReadFailure> {
        self.map_err(|()| ReadFailure)
    }
}

trait ReadSlice<'a>: Sized {
    fn read_at<T>(self) -> Result<&'a [T], ()> {
        Ok(&[])
    }

    fn read_shared<T>(&self) -> Result<&'a [T], ()> {
        Ok(&[])
    }
}

impl<'a> ReadSlice<'a> for &'a [u8] {}

fn read_owned<'a, R: ReadSlice<'a>>(data: R) -> Result<&'a [u32], ReadFailure> {
    data.read_at().with_read_failure()
}

fn read_shared<'a, R: ReadSlice<'a>>(data: R) -> Result<&'a [u32], ReadFailure> {
    data.read_shared().with_read_failure()
}

fn main() {
    let bytes = &[1u8][..];
    assert!(read_owned(bytes).unwrap_or_else(|_| panic!()).is_empty());
    assert!(read_shared(bytes).unwrap_or_else(|_| panic!()).is_empty());
}
