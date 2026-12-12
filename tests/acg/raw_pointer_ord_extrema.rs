#![allow(ambiguous_wide_pointer_comparisons)]

use std::ptr;

fn main() {
    let mut bytes = [10u8, 20, 30];
    let begin = bytes.as_mut_ptr();
    let end = begin.wrapping_add(2);
    let first = Ord::min(end, begin);
    let last = begin.max(end);
    let begin_const = begin as *const u8;
    let first_const = begin_const.min(end);
    println!("{} {} {}", unsafe { *first }, unsafe { *last }, unsafe { *first_const });

    let short = ptr::slice_from_raw_parts(begin, 1);
    let long = ptr::slice_from_raw_parts(begin, 3);
    let next = ptr::slice_from_raw_parts(begin.wrapping_add(1), 1);
    let mut current = long;
    let first = current.min({
        current = next;
        current
    });
    println!("{} {} {}", short.min(long).len(), long.max(short).len(), first.len());
}
