// `iter::from_fn(f)` (aho-corasick's `State::transitions`, an `-> impl Iterator` of one), its Item the closure's (#262)
use std::iter;
#[derive(Clone, Copy)]
enum Trans<'a> { Sparse { classes: &'a [u32], nexts: &'a [u32] }, One { class: u8, next: u32 } }
struct State<'a> { trans: Trans<'a> }
impl<'a> State<'a> {
    fn transitions(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        let mut i = 0;
        core::iter::from_fn(move || match self.trans {
            Trans::Sparse { classes, nexts } => {
                if i >= nexts.len() {
                    return None;
                }
                let chunk = classes[i / 4];
                let class = chunk.to_ne_bytes()[i % 4];
                let next = nexts[i];
                i += 1;
                Some((class, next))
            }
            Trans::One { class, next } => {
                if i == 0 {
                    i += 1;
                    Some((class, next))
                } else {
                    None
                }
            }
        })
    }
}
fn countdown(n: u32) -> impl Iterator<Item = u32> {
    let mut k = n;
    std::iter::from_fn(move || if k == 0 { None } else { k -= 1; Some(k) })
}
fn main() {
    let c = [0x04030201u32, 0x08070605];
    let n = [10u32, 20, 30, 40, 50];
    let s = State { trans: Trans::Sparse { classes: &c, nexts: &n } };
    println!("{:?}", s.transitions().collect::<Vec<_>>());
    let s = State { trans: Trans::One { class: 7, next: 9 } };
    println!("{:?}", s.transitions().collect::<Vec<_>>());
    for x in countdown(3) {
        println!("{}", x);
    }
    let mut m = 0;
    let sq: Vec<i64> = iter::from_fn(|| { m += 1; if m <= 4 { Some(m * m) } else { None } }).collect();
    println!("{:?} {}", sq, countdown(5).sum::<u32>());
}
