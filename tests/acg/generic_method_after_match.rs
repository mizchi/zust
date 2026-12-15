use std::pin::Pin;

trait Session {
    fn get_mut(&mut self) -> (u32, u32, u32, u32);
}

struct TlsStream;

impl TlsStream {
    fn get_mut(&mut self) -> (u32, u32) { (4, 5) }
}

impl Session for TlsStream {
    fn get_mut(&mut self) -> (u32, u32, u32, u32) { (10, 11, 12, 9) }
}

enum Handshake<S> {
    Running(S),
    End,
    Alert,
}

impl<S: Session + Unpin> Handshake<S> {
    fn poll(self: Pin<&mut Self>) -> u32 {
        let state = self.get_mut();
        let mut stream = match std::mem::replace(state, Self::End) {
            Self::Running(stream) => stream,
            Self::End => return 0,
            Self::Alert => loop {
                if std::hint::black_box(true) {
                    return 0;
                }
            },
        };
        let (a, b, c, d) = stream.get_mut();
        a + b + c + d
    }
}

fn main() {
    let mut stream = TlsStream;
    assert_eq!(stream.get_mut(), (4, 5));
    assert_eq!(Pin::new(&mut Handshake::Running(stream)).poll(), 42);
    assert_eq!(Pin::new(&mut Handshake::<TlsStream>::Alert).poll(), 0);
}
