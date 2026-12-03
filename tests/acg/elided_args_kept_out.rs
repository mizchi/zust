// A visitor whose type holds a reference (`P<'b>`, `Writer<&mut Formatter>`) is given a borrow of a local frame by a
// method whose signature writes no lifetime of the argument: it cannot keep it, so the frame may move after the call
// (regex-syntax's ast/visitor.rs `visit_class`, with ast/print.rs's Writer)
use std::fmt;

pub struct Op { pub k: u8 }
trait Visitor {
    type Err;
    fn op_in(&mut self, _op: &Op) -> Result<(), Self::Err> { Ok(()) }
}
enum Frame<'a> { Rhs { op: &'a Op }, Done }
impl<'a> Frame<'a> {
    fn child(&self) -> Option<&'a Op> { match *self { Frame::Rhs { op } => Some(op), Frame::Done => None } }
}
struct H<'a> { st: Vec<Frame<'a>> }
impl<'a> H<'a> {
    fn go<V: Visitor>(&mut self, v: &mut V) -> Result<u8, V::Err> {
        let mut sum = 0;
        loop {
            let x = match self.st.pop() { None => return Ok(sum), Some(f) => f };
            if let Frame::Rhs { ref op, .. } = x {
                v.op_in(op)?;
            }
            sum += x.child().map_or(0, |o| o.k);
            if sum > 100 {
                self.st.push(x);
                break;
            }
        }
        Ok(sum)
    }
}

// the trait's default method
struct Count<'b>(&'b mut u32);
impl<'b> Visitor for Count<'b> { type Err = (); }
// an override in an impl that names a lifetime
struct Tally<'b>(&'b mut u32);
impl<'b> Visitor for Tally<'b> {
    type Err = ();
    fn op_in(&mut self, op: &Op) -> Result<(), ()> { *self.0 += op.k as u32; Ok(()) }
}
// a writer over a Formatter
struct Writer<W> { wtr: W }
impl<W: fmt::Write> Visitor for Writer<W> {
    type Err = fmt::Error;
    fn op_in(&mut self, op: &Op) -> fmt::Result { write!(self.wtr, "[{}]", op.k) }
}
struct Show<'o>(&'o [Op]);
impl fmt::Display for Show<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut h = H { st: self.0.iter().map(|op| Frame::Rhs { op }).collect() };
        h.st.push(Frame::Done);
        h.go(&mut Writer { wtr: f }).map(|_| ())
    }
}

fn main() {
    let ops = [Op { k: 3 }, Op { k: 4 }];
    let mut n = 0;
    let mut h = H { st: ops.iter().map(|op| Frame::Rhs { op }).collect() };
    println!("{:?} {}", h.go(&mut Count(&mut n)), n);
    let mut t = 0;
    let mut h = H { st: ops.iter().map(|op| Frame::Rhs { op }).collect() };
    println!("{:?} {}", h.go(&mut Tally(&mut t)), t);
    println!("{}", Show(&ops));
}
