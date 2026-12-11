trait IntoParallelIterator {
    type Item;
    fn item(self) -> Self::Item;
}
trait FromParallelIterator<T> {
    fn from_par_iter<I: IntoParallelIterator<Item = T>>(iter: I) -> Self;
}
struct One<T>(T);
impl<T> IntoParallelIterator for One<T> {
    type Item = T;
    fn item(self) -> T {
        self.0
    }
}
struct TextBox(Box<str>);

macro_rules! collect {
    ($item:ty, $convert:expr) => {
        impl FromParallelIterator<$item> for String {
            fn from_par_iter<I: IntoParallelIterator<Item = $item>>(iter: I) -> Self {
                $convert(iter.item())
            }
        }
        impl FromParallelIterator<$item> for TextBox {
            fn from_par_iter<I: IntoParallelIterator<Item = $item>>(iter: I) -> Self {
                TextBox(String::from_par_iter(iter).into_boxed_str())
            }
        }
    };
}
collect!(char, |c: char| c.to_string());
collect!(Box<str>, |s: Box<str>| s.into_string());
collect!(String, |s: String| s);
fn main() {
    let first = <TextBox as FromParallelIterator<char>>::from_par_iter(One('x'));
    let second =
        <TextBox as FromParallelIterator<String>>::from_par_iter(One("sample".to_string()));
    let third = <TextBox as FromParallelIterator<Box<str>>>::from_par_iter(One("box"
        .to_string()
        .into_boxed_str()));
    assert_eq!(&*first.0, "x");
    assert_eq!(&*second.0, "sample");
    assert_eq!(&*third.0, "box");
}
