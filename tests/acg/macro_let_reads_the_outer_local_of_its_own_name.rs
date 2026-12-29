// A macro's `let sy = sy + y;` reads the fn's own `sy` in its initializer, where the let's binding is not in scope yet,
// while later uses read the binding (image's `copy_within_impl_!`). After a let of the template that binds the name,
// an initializer reads that binding instead; a range's `1..end` reads the outer one too
fn copy(sx: u32, sy: u32, w: u32, h: u32) -> Vec<(u32, u32)> {
    let mut out = vec![];
    macro_rules! walk {
        ($xiter:expr, $yiter:expr) => {
            for y in $yiter {
                let sy = sy + y;
                for x in $xiter {
                    let sx = sx + x;
                    out.push((sx, sy));
                }
            }
        };
    }
    if sx < 5 { walk!((0..w).rev(), 0..h) } else { walk!(0..w, (0..h).rev()) }
    out
}
fn twice(n: u32) -> u32 {
    macro_rules! step {
        () => {{
            let n = n * 10;
            let n = n + 1;
            n
        }};
    }
    step!() + n
}
fn range_to(end: usize) -> usize {
    macro_rules! upto {
        () => {{
            let end = 1..end;
            end.end - end.start
        }};
    }
    upto!()
}
fn main() {
    println!("{:?} {:?}", copy(1, 10, 2, 2), copy(7, 20, 1, 2));
    println!("{} {}", twice(4), range_to(5));
}
