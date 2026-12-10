// A Copy field holding references, read through a `&mut` binding of an enum's payload (`sp.0` with
// `sp: &mut Pts<'a>`): it holds what the payload holds, not the binding's loan (ttf-parser's gvar.rs)
#[derive(Clone, Debug)]
struct Pts<'a>(&'a [u8], usize);
impl<'a> Pts<'a> { fn next(&mut self) -> Option<bool> { let v = *self.0.get(self.1)?; self.1 += 1; Some(v % 2 == 1) } }
#[derive(Debug)]
struct Tup<'a> { set_points: Option<Pts<'a>>, n: u32, prev: Option<u32> }
fn infer(t: &Tup, p: Pts) -> u32 { t.n + p.1 as u32 }
fn apply(ts: &mut [Tup], last: bool) -> Option<u32> {
    let mut x = 0;
    for tuple in ts.iter_mut() {
        if let Some(ref mut set_points) = tuple.set_points {
            if set_points.next()? {
                tuple.prev = Some(1);
            } else {
                let set_points = set_points.clone();
                x += infer(tuple, set_points);
            }
            if last { tuple.prev = None; }
        }
    }
    Some(x)
}
fn main() { let d = [2u8, 1]; let mut v = vec![Tup { set_points: Some(Pts(&d, 0)), n: 1, prev: None }]; println!("{:?} {:?}", apply(&mut v, false), v); }
