// A slice's method of `&mut self` named as a value, zune-jpeg's `out_bot.map(<[u8]>::as_mut_ptr)`: a fn of a
// `&mut [T]`, as its `&self` ones are of a `&[T]`

fn fill(out: Option<&mut [u8]>, v: u8) {
    let p = out.map(<[u8]>::as_mut_ptr);
    if let Some(p) = p {
        unsafe { *p = v };
    }
}

fn main() {
    let mut a = [1u8, 2, 3];
    fill(Some(&mut a[..]), 9);
    fill(None, 7);
    let n: usize = Some(&mut a[..]).map(<[u8]>::iter_mut).map_or(0, |it| it.map(|x| { *x += 1; 1 }).sum());
    let mut b = [4u16, 5, 6];
    let p = Some(&mut b[1..]).map(<[u16]>::as_mut_ptr).unwrap();
    unsafe { *p += 10 };
    println!("{:?} {:?} {}", a, b, n);
}
