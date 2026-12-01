use std::borrow::Cow;

fn main() {
    let bytes: Vec<Cow<'_, [u8]>> = vec![
        Cow::Borrowed(b"plain"),
        Cow::Owned(vec![b'x', b'y']),
        Cow::Borrowed(b""),
    ];
    let single = bytes.join(&b' ');
    let multiple = bytes.as_slice().join(&b"--"[..]);
    let empty = bytes.join(&b""[..]);
    let zero: [Cow<'_, [u8]>; 0] = [];
    println!("{:?} {:?} {:?} {:?}", single, multiple, empty, zero.join(&b'!'));

    let digits: [Cow<'_, [u16]>; 2] = [Cow::Owned(vec![1u16]), Cow::Borrowed(&[2u16, 3])];
    let inferred = digits.join(&0);
    println!("{:?}", inferred);

    let words = [String::from("a"), String::from("b")];
    let more = vec![String::from("c")];
    let sep = String::from("/");
    let source: [Cow<'_, [String]>; 2] = [Cow::Borrowed(&words), Cow::Owned(more)];
    let joined = source.join(&sep);
    println!("{:?} {:?}", joined, source[0]);
}
