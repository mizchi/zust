// A Vec into a boxed array, `Box<[T; N]>`, by try_into: Ok with the elements where the length is N, else Err with
// the Vec back (zopfli's `.collect::<Vec<_>>().try_into().unwrap()` as a `Box<[usize; N]>`)
const N: usize = 4;
fn hist(v: &[usize]) -> (Box<[usize; N]>, [u8; 2]) {
    (
        v.iter().map(|&x| x * 2).collect::<Vec<_>>().try_into().unwrap(),
        vec![1u8, 2].try_into().unwrap(),
    )
}
fn main() {
    let (b, a) = hist(&[1, 2, 3, 4]);
    println!("{:?} {:?}", b, a);
    let r: Result<Box<[i32; 3]>, Vec<i32>> = vec![1, 2].try_into();
    println!("{:?}", r);
    let ok: Box<[String; 2]> = vec![String::from("a"), String::from("b")].try_into().unwrap();
    println!("{:?} {}", ok, ok.len());
}
