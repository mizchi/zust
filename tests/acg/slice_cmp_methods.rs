// `x.eq(y)` / `ne` / `lt` on slices and arrays: the comparison of the elements (fixedbitset's `Block` slices)
#[derive(PartialEq, PartialOrd, Clone, Copy, Debug)]
struct Block(u64);
fn main() {
    let a = [Block(1), Block(2)];
    let b = [Block(1), Block(2)];
    let (x, y): (&[Block], &[Block]) = (&a, &b);
    println!("{} {}", x.eq(y), x == y);
    println!("{} {}", x.ne(&b[..1]), *x != b[..1]);
    println!("{} {}", x.lt(y), x.le(y));
    let i = [1, 2, 3];
    let j: &[i32] = &i;
    println!("{} {}", j.eq(&i[..]), i.eq(&[1, 2, 3]));
    println!("{}", j.ne(&i[1..]));
    println!("{} {}", j.lt(&i[1..]), j.ge(&i[1..]));
    let v = vec![1u8, 2];
    println!("{}", v.eq(&vec![1u8, 2]));
    println!("{}", v.as_slice().eq(&[1u8, 2][..]));
}
