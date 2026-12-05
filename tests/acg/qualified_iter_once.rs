use core::iter;
use std::sync;

fn via_core(value: u8) -> core::iter::Once<u8> {
    core::iter::once(value)
}

fn first(mut values: iter::Once<u8>) -> Option<u8> {
    values.next()
}

fn via_std(value: u8) -> std::iter::Once<u8> {
    std::iter::once(value)
}

fn main() {
    let sync_once = sync::Once::new();
    sync_once.call_once(|| println!("sync"));
    println!("{:?} {:?}", first(via_core(7)), first(via_std(9)));
}
