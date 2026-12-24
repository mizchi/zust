use std::ops::Add;

struct End;
struct Pair<X, Y>(X, Y);

impl<T> Add<T> for End {
    type Output = T;
    fn add(self, t: T) -> T { t }
}

impl<X, Y, R, Rest: Sized> Add<R> for Pair<X, Y>
where
    Y: Add<R, Output = Rest>,
{
    type Output = Pair<X, Rest>;
    fn add(self, r: R) -> Self::Output { Pair(self.0, self.1 + r) }
}

fn main() {
    let pair: <Pair<bool, Pair<u8, End>> as Add<i32>>::Output =
        Pair(true, Pair(3u8, End)) + 42i32;
    println!("{} {} {}", pair.0, pair.1.0, pair.1.1);
}
