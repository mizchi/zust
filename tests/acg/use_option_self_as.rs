use Option::{self as State, None as Ended, Some as InProgress};
use Option::{self as Cur, None as NotYet, Some as Populated};
struct P { s: State<u8>, c: Cur<u16> }
fn main() {
    let p = P { s: InProgress(1), c: NotYet };
    let q = P { s: Ended, c: Populated(7) };
    let fallback: u16 = (NotYet).unwrap_or(10);
    assert_eq!(fallback, 10);
    let empty: Cur<u16> = NotYet.take();
    assert_eq!(empty, NotYet);
    println!("{:?} {:?} {:?} {:?}", p.s, p.c, q.s, q.c);
}
