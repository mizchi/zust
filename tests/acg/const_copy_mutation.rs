// Constants a mutation of a copy must leave alone, next to reads of them that borrow static data
use std::ops::{Deref, DerefMut};
#[derive(Clone, Copy, Debug, PartialEq)]
struct P { a: u64, b: [u32; 3] }
impl P {
    fn get(&self) -> &P { self }
    fn bump(&mut self) -> &mut P { self.a += 1; self.b[0] += 10; self }
    fn by_val(mut self) -> P { self.a = 77; self.b[1] = 0; self }
    fn peek_b(&self) -> &[u32] { &self.b }
}
trait T2 { fn both(&mut self) -> u64; fn sh(&self) -> &Self { self } }
impl T2 for P { fn both(&mut self) -> u64 { self.a *= 2; self.a } }
#[derive(Clone, Copy, Debug)]
struct D(P);
impl Deref for D { type Target = P; fn deref(&self) -> &P { &self.0 } }
impl DerefMut for D { fn deref_mut(&mut self) -> &mut P { &mut self.0 } }
const fn mk(n: u64) -> P { let mut p = P { a: n, b: [3, 2, 1] }; let mut i = 0; while i < 3 { p.b[i] += n as u32; i += 1; } p }
const E: P = P { a: 1, b: [6, 5, 4] };
const X: P = mk(5);
const DE: D = D(E);
const DX: D = D(mk(9));
const EA: [u32; 3] = [9, 8, 7];
const XA: [u32; 3] = mk(6).b;
const R: std::ops::Range<u32> = 0..3;
const O: Option<P> = Some(mk(4));
fn main() { more(); more();
    for round in 0..2 {
        println!("{round} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", E.get(), X.get(), DE.get(), DX.get(), EA.iter().as_slice(), XA.iter().as_slice(), R, O.as_ref());
        println!("{:?} {:?} {:?} {:?}", E.bump(), X.bump(), DE.bump(), DX.bump());
        println!("{:?} {:?} {:?} {:?}", E.by_val(), X.by_val(), DE.by_val(), DX.by_val());
        println!("{} {} {}", E.both(), X.both(), DX.both());
        E.b.sort(); X.b.sort(); EA.sort(); XA.sort(); XA.reverse(); EA.swap(0, 2); DX.b.sort();
        println!("{:?} {:?}", R.next(), R.next());
        for x in XA.iter_mut() { *x = 0; }
        for x in EA.iter_mut() { *x = 0; }
        for x in &mut XA { *x = 1; }
        X.a = 5000; E.a = 5000; XA[0] = 5000; EA[0] = 5000; X.b[1] = 4;
        *(&mut X) = E; (&mut XA)[1] = 3; (&mut EA)[1] = 3;
        let m: &mut P = &mut X; m.a = 9; m.bump();
        if let Some(ref mut p) = O { p.a = 0; }
        match X { P { ref mut a, .. } => *a = 0 }
        match X { P { ref a, b } => println!("{a} {b:?}") }
        if let Some(p) = O.as_mut() { p.a = 0; }
        O.take();
        let mut v = X; v.bump(); let w = { let mut c = XA; c[2] = 1; c };
        println!("{v:?} {w:?} {:?}", X.get().by_val());
        println!("{:?} {:?} {:?}", X.peek_b(), X.sh(), X.b.iter().rev().map(|x| { let mut y = *x; y += 1; y }).collect::<Vec<_>>());
        XA.first_mut().map(|x| *x = 12); EA.last_mut().map(|x| *x = 12);
        XA.fill(3); EA.fill(3); XA.copy_from_slice(&EA); XA.as_mut_slice()[0] = 1; XA.rotate_left(1);
        let mut it = XA.iter(); it.next(); println!("{:?} {}", it.as_slice(), XA.iter().zip(XA.iter_mut()).map(|(a, b)| { *b += 1; *a }).sum::<u32>());
    }
}
fn more() { for (i, x) in XA.iter_mut().enumerate() { *x += i as u32; } for x in XA.iter_mut().rev() { *x = 0; } for (i, x) in (&mut XA).iter_mut().enumerate() { *x = i as u32; } for x in XA.iter().rev() { print!("{x} "); } for c in XA.chunks_mut(2) { c[0] = 0; } for c in XA.chunks(2) { print!("{c:?}"); } println!("{:?} {:?}", XA, &XA[1..]); }
