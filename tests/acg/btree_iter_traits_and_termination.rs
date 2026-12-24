// btree_map's ValuesMut / Keys / Values / RangeMut as std's traits see them, and std::process::Termination with
// ExitCode's From<u8> and Default
use std::collections::btree_map::{self, BTreeMap};
use std::iter::FusedIterator;
use std::process::{ExitCode, Termination};

fn drain_fused<I: FusedIterator>(mut it: I) -> usize {
    let mut n = 0;
    while it.next().is_some() {
        n += 1;
    }
    // (a fused iterator stays done)
    assert!(it.next().is_none());
    n
}

fn empty<I: Default + Iterator>() -> usize {
    I::default().count()
}

fn code<T: Into<ExitCode>>(t: T) -> ExitCode {
    t.into()
}

fn report_all<T: Termination>(ts: Vec<T>) -> Vec<ExitCode> {
    ts.into_iter().map(|t| t.report()).collect()
}

fn main() {
    let mut m = BTreeMap::new();
    m.insert(2, 20);
    m.insert(1, 10);
    m.insert(3, 30);
    {
        let vs: btree_map::ValuesMut<i32, i32> = m.values_mut();
        println!("{}", vs.len());
    }
    for v in m.values_mut() {
        *v += 1;
    }
    let vs = m.values_mut();
    println!("{} {:?}", vs.len(), vs.rev().map(|v| *v).collect::<Vec<_>>());
    println!("{} {}", drain_fused(m.keys()), drain_fused(m.values()));
    println!("{} {}", drain_fused(m.values_mut()), drain_fused(m.iter()));
    println!("{} {} {}", empty::<btree_map::Keys<i32, i32>>(), empty::<btree_map::Values<i32, i32>>(), empty::<btree_map::ValuesMut<i32, i32>>());
    let r: btree_map::RangeMut<i32, i32> = Default::default();
    println!("{:?}", r);
    println!("{}", drain_fused(btree_map::RangeMut::<i32, i32>::default()));

    let c = code(3u8);
    println!("{} {} {}", c == ExitCode::from(3), c == ExitCode::SUCCESS, ExitCode::default() == ExitCode::SUCCESS);
    let reports = report_all(vec![Ok::<(), String>(()), Err("bad".to_string())]);
    println!("{} {}", reports[0] == ExitCode::SUCCESS, reports[1] == ExitCode::FAILURE);
    let units = report_all(vec![(), ()]);
    println!("{} {}", units[1] == ExitCode::SUCCESS, ExitCode::from(7).report() == code(7u8));
}
