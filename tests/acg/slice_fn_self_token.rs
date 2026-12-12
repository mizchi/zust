trait Stream {
    type Token;
    fn offset_for<P>(&self, predicate: P) -> Option<usize>
    where
        P: Fn(Self::Token) -> bool;
}

impl<T: Clone> Stream for &[T] {
    type Token = T;

    fn offset_for<P>(&self, predicate: P) -> Option<usize>
    where
        P: Fn(Self::Token) -> bool,
    {
        self.iter().position(|token| predicate(token.clone()))
    }
}

fn main() {
    let offset = "a'b".as_bytes().offset_for(|byte| byte == b'\'');
    assert_eq!(offset, Some(1));
}
