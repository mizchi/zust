use std::collections::VecDeque;

struct Variant {
    n: u32,
    force: bool,
}

// (bindgen's enum codegen: variants deferred to the end, taken back by the closure of `or_else`; what `pop_front`
// gives back holds what the deque holds, not the closure's borrow of it)
fn run(vs: &[Variant]) -> Vec<u32> {
    let mut out = vec![];
    let mut deferred = VecDeque::new();
    let mut iter = vs.iter().peekable();
    while let Some(v) = iter.next().or_else(|| deferred.pop_front()) {
        if v.force && iter.peek().is_some() {
            deferred.push_back(v);
            continue;
        }
        out.push(v.n);
    }
    out
}

fn main() {
    let vs = vec![
        Variant { n: 1, force: true },
        Variant { n: 2, force: false },
        Variant { n: 3, force: true },
        Variant { n: 4, force: false },
    ];
    println!("{:?}", run(&vs));
    let a = 1u32;
    let b = 2u32;
    let mut deferred: VecDeque<&u32> = VecDeque::new();
    deferred.push_back(&a);
    let mut it = [&b].into_iter();
    let x = it.next().or_else(|| deferred.pop_front());
    deferred.push_back(&b);
    println!("{:?} {}", x, deferred.len());
}
