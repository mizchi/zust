// A `Cow<[T]>` compared by its slice, whichever is Borrowed or Owned, with another Cow, a `&[T]` or a Vec (globset's
// `got == &b".."[..]`: "mismatched types: expected `Cow<[u8]>`, found `&[u8]`" before; a Borrowed and an Owned Cow of
// the same elements were unequal)
use std::borrow::Cow;

fn file_name<'a>(path: &Cow<'a, [u8]>) -> Option<Cow<'a, [u8]>> {
    let last_slash = path.iter().rposition(|&b| b == b'/').map(|i| i + 1).unwrap_or(0);
    let got = match *path {
        Cow::Borrowed(path) => Cow::Borrowed(&path[last_slash..]),
        Cow::Owned(ref path) => Cow::Owned(path[last_slash..].to_vec()),
    };
    if got == &b".."[..] {
        return None;
    }
    Some(got)
}

fn main() {
    let borrowed: Cow<[u8]> = Cow::Borrowed(b"a/..");
    let owned: Cow<[u8]> = Cow::Owned(b"b/c".to_vec());
    println!("{:?} {:?}", file_name(&borrowed), file_name(&owned));
    let x: Cow<[u8]> = Cow::Borrowed(b"x");
    let y: Cow<[u8]> = Cow::Owned(vec![b'x']);
    let n: Cow<[i32]> = Cow::Owned(vec![1, 2]);
    println!("{} {} {} {} {}", x == y, x != y, n == Cow::Borrowed(&[1, 2][..]), n == vec![1, 2], y == &b"y"[..]);
    assert_eq!(n, vec![1, 2]);
    assert_ne!(x, &b"z"[..]);
}
