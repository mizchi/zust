use Option::{self as State, None as Ended, Some as InProgress};
use Option::{self as Cur, None as NotYet, Some as Populated};
struct P { s: State<u8>, c: Cur<u16> }
fn main() {
    let p = P { s: InProgress(1), c: NotYet };
    let q = P { s: Ended, c: Populated(7) };
    println!("{:?} {:?} {:?} {:?}", p.s, p.c, q.s, q.c);
}
