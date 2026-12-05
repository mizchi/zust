#[derive(Clone)]
struct Record(String);

fn main() {
    let mut original = Box::new(Record(String::from("first")));
    let copy = original.clone();
    original.0.push('!');
    assert_eq!(copy.0, "first");
    assert_eq!(original.0, "first!");

    let values: Box<[u16]> = vec![5, 7].into_boxed_slice();
    let copy = values.clone();
    assert_eq!(&*copy, &[5, 7]);
}
