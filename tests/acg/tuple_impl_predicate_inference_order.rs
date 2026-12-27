// A later bound on Q fixes the input of P. Reversing the tuple
// should let the caller infer the same input.
trait Read<I, O> {
    fn read(self, input: I) -> O;
    fn map<F: FnOnce(O) -> i32>(self, f: F) -> i32
    where
        Self: Sized,
        I: Default,
    {
        f(self.read(I::default()))
    }
}
struct Any;
impl<I> Read<I, u8> for Any {
    fn read(self, _: I) -> u8 {
        2
    }
}
struct Fixed;
impl Read<i32, i32> for Fixed {
    fn read(self, n: i32) -> i32 {
        n + 7
    }
}
impl<I: Copy, A, B, P, Q> Read<I, (A, B)> for (P, Q)
where
    P: Read<I, A>,
    Q: Read<I, B>,
{
    fn read(self, n: I) -> (A, B) {
        (self.0.read(n), self.1.read(n))
    }
}

fn main() {
    println!("{}", (Any, Fixed).map(|(a, b)| i32::from(a) + b));
    println!("{}", (Fixed, Any).map(|(a, b)| a + i32::from(b)));
}
