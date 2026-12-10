#![allow(non_snake_case)]
// A closure captures locals whose names start with an uppercase letter (`let (FromA, _) = ..`, a closure's
// parameter, a `for` pattern), while a bare `None` in a match arm stays a path pattern
fn main() {
    let mut res = (Vec::new(), 0);
    let (FromA, _) = &mut res;
    [1, 2].iter().for_each(|x| FromA.push(*x));
    let Up = 5;
    let g = || Up + 1;
    let h = |K: i32| (0..2).map(move |i| K + i).sum::<i32>();
    let mut total = 0;
    for (I, J) in [(1, 2), (3, 4)] {
        let add = || I * J;
        total += add();
    }
    let opt: Option<i32> = None;
    let r = match opt {
        None => (|| None::<i32>)(),
        Some(v) => Some(v),
    };
    println!("{:?} {} {} {} {:?}", res.0, g(), h(10), total, r);
}
