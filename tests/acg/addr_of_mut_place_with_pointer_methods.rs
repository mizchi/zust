// `addr_of_mut!` / `addr_of!` of a place whose path calls a raw pointer's methods (unsafe-libyaml 0.2's DEQUEUE!,
// `addr_of_mut!(*{ let head = q.head; q.head = q.head.wrapping_offset(1); head })`, and `addr_of_mut!((*p
// .wrapping_offset(i)).references)`): the place is typed as type inference read it.
use core::ptr::{addr_of, addr_of_mut};

#[derive(Clone, Copy)]
struct Tok {
    v: i32,
}
struct Queue {
    start: *mut Tok,
    head: *mut Tok,
}

#[derive(Clone, Copy)]
struct Anchor {
    references: i32,
    serialized: i32,
}
struct Emitter {
    anchors: *mut Anchor,
}

macro_rules! dequeue {
    ($queue:expr) => {
        *{
            let head = $queue.head;
            $queue.head = $queue.head.wrapping_offset(1);
            head
        }
    };
}

fn take(t: *mut Tok) -> i32 {
    unsafe { (*t).v }
}

fn main() {
    let mut v = vec![Tok { v: 3 }, Tok { v: 4 }, Tok { v: 5 }];
    let p = v.as_mut_ptr();
    let mut q = Queue { start: p, head: p };
    let qp: *mut Queue = &mut q;
    let mut anchors = vec![Anchor { references: 0, serialized: 5 }, Anchor { references: 0, serialized: 6 }];
    let mut em = Emitter { anchors: anchors.as_mut_ptr() };
    let emitter: *mut Emitter = &mut em;
    let index = 2;
    unsafe {
        let a = take(addr_of_mut!(dequeue!((*qp))));
        let b = take(addr_of_mut!(dequeue!(*qp)));
        let c = addr_of_mut!(*{
            let head = (*qp).head;
            (*qp).head = (*qp).head.wrapping_offset(1);
            head
        });
        println!("{} {} {} {}", a, b, (*c).v, q.head.offset_from(q.start));
        let fresh = addr_of_mut!((*((*emitter).anchors).wrapping_offset((index - 1) as isize)).references);
        *fresh += 1;
        let s = addr_of!((*(*emitter).anchors.wrapping_offset(0)).serialized);
        let mut x = 3;
        let px = addr_of_mut!(x);
        *px += 4;
        println!("{} {} {}", anchors[1].references, *s, x);
    }
}
