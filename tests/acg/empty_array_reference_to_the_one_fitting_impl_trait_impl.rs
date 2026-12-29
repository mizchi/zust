// An empty array passed by reference to an `impl Trait` parameter: the element type of the one impl for a
// reference whose self type it fits, `&[u8; N]` beside impls for `&[u8]`, `&str` and `()` (ureq's `send(&[])`)
pub trait AsBody {
    fn size(&self) -> usize;
}
impl AsBody for &[u8] {
    fn size(&self) -> usize {
        self.len()
    }
}
impl AsBody for &str {
    fn size(&self) -> usize {
        self.len() + 100
    }
}
impl<const N: usize> AsBody for &[u8; N] {
    fn size(&self) -> usize {
        N + 1000
    }
}
impl AsBody for () {
    fn size(&self) -> usize {
        7
    }
}
impl AsBody for String {
    fn size(&self) -> usize {
        self.len() + 10
    }
}

struct Request(u8);
impl Request {
    fn send(self, data: impl AsBody) -> usize {
        data.size() + self.0 as usize
    }
    fn send_empty(self) -> usize {
        self.send(&[])
    }
}

fn post<B: AsBody>(body: B) -> usize {
    body.size()
}

fn main() {
    println!("{}", Request(1).send_empty());
    println!("{}", Request(2).send(&[1u8, 2]));
    println!("{}", Request(3).send(()));
    println!("{}", post(&[]));
    println!("{}", post("abc"));
}
