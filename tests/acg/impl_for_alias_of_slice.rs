// A trait impl for a type alias of a slice or an array, as serde_with writes its sequence impls
// (`type Slice<T> = [T]; impl<T, U> SerializeAs<Slice<T>> for Slice<U>`).
trait Show {
    fn show(&self) -> String;
}

impl Show for u8 {
    fn show(&self) -> String {
        format!("b{self}")
    }
}

type Slice<T> = [T];
type BoxedSlice<T> = Box<[T]>;
type Bytes = [u8];
type Pair<T> = [T; 2];

impl<T: Show> Show for Slice<T> {
    fn show(&self) -> String {
        self.iter().map(|x| x.show()).collect::<Vec<_>>().join(",")
    }
}

impl<T: Show> Show for BoxedSlice<T> {
    fn show(&self) -> String {
        format!("box[{}]", self.iter().map(|x| x.show()).collect::<Vec<_>>().join(","))
    }
}

impl<T: Show> Show for Pair<T> {
    fn show(&self) -> String {
        format!("pair({} {})", self[0].show(), self[1].show())
    }
}

trait Len {
    fn count(&self) -> usize;
}

impl Len for Bytes {
    fn count(&self) -> usize {
        self.len()
    }
}

fn total<T: Show + ?Sized>(x: &T) -> usize {
    x.show().len()
}

fn main() {
    let v = [1u8, 2, 3];
    println!("{}", v[..].show());
    let b: Box<[u8]> = Box::new([4u8, 5]);
    println!("{}", b.show());
    println!("{}", [6u8, 7].show());
    println!("{} {}", v[1..].count(), total(&v[..]));
}
