// The result of `mem::replace` / `mem::take` / a generic `fn(&mut T, ..) -> T` through a reference local holds what
// the referent holds, not the reference's own borrow: it outlives the array the reference borrowed.
fn rep<T>(dest: &mut T, src: T) -> T {
    core::mem::replace(dest, src)
}

fn split(mut out: &mut [u8]) -> (usize, usize, usize) {
    let mut last: Option<&[u8]> = None;
    let mut taken: Option<&mut [u8]> = None;
    let mut own: Option<&mut [u8]> = None;
    for round in 0..2 {
        let mut target: [&mut [u8]; 2] = Default::default();
        let (into, tail) = out.split_at_mut(1);
        target[0] = into;
        let (into, tail) = tail.split_at_mut(1);
        target[1] = into;
        out = tail;
        if let Some(new_last) = target[..1].last_mut() {
            let slice = core::mem::replace(new_last, &mut []);
            last = Some(&*slice);
        }
        let second = &mut target[1];
        if round == 0 {
            taken = Some(core::mem::take(second));
        } else {
            own = Some(rep(second, &mut []));
        }
    }
    if let Some(t) = taken.as_mut() {
        t[0] += 10;
    }
    (last.map_or(0, |l| l[0] as usize), taken.map_or(0, |t| t[0] as usize), own.map_or(0, |o| o[0] as usize))
}

fn main() {
    let mut buf = [1u8, 2, 3, 4, 5];
    println!("{:?}", split(&mut buf));
    let mut x: &mut [u8] = &mut [7, 8];
    let r = &mut x;
    let s = core::mem::take(r);
    s[1] = 9;
    println!("{:?} {}", s, x.len());
}
