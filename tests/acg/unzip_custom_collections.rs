// Collecting token pairs in proc macros needs two user-defined
// collections. The two destinations may also have different types.
#[derive(Default, Debug)]
struct Words(Vec<i32>);

impl Extend<i32> for Words {
    fn extend<I: IntoIterator<Item = i32>>(&mut self, iter: I) {
        for value in iter {
            self.0.push(value);
        }
    }
}

fn main() {
    let pairs = vec![(2, 4), (5, 8)];
    let (left, right): (Words, Words) = pairs.into_iter().unzip();
    println!("{:?} {:?}", left.0, right.0);
    let (a, b): (Words, Vec<_>) = (0..3).map(|i| (i, i * 3)).unzip();
    println!("{:?} {:?}", a.0, b);
    let (letters, digits): (String, String) = "abc".chars().zip("123".chars()).unzip();
    println!("{letters} {digits}");
    let (empty, numbers) = Vec::<(i32, i32)>::new()
        .into_iter()
        .unzip::<_, _, Words, Words>();
    println!("{:?} {:?}", empty.0, numbers.0);
}
