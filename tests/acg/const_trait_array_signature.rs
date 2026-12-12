trait Convert<const N: usize, T>
where
    Self: Sized,
{
    fn convert(source: &[T; N]) -> [Self; N];
}

#[derive(Clone, Copy)]
struct Wrapper<T>(T);

impl<const N: usize> Convert<N, u32> for Wrapper<u32> {
    fn convert(source: &[u32; N]) -> [Self; N] {
        let mut out = [Self(0); N];
        for i in 0..N {
            out[i] = Self(source[i]);
        }
        out
    }
}

fn main() {
    let mapped = Wrapper::convert(&[3u32, 9]);
    println!("{} {}", mapped[0].0, mapped[1].0);
}
