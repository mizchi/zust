use std::iter::{self, FusedIterator};

fn len_of<I: ExactSizeIterator>(it: I) -> usize {
    it.len()
}

fn fused<I: FusedIterator>(it: I) -> Vec<I::Item> {
    it.collect()
}

fn needs_drop_impl<X: Drop>() -> &'static str {
    "has a Drop impl"
}

fn main() {
    // Take of the endless sources knows its length
    println!("{}", iter::repeat(7).take(3).len());
    let mut n = 0;
    let counted = iter::repeat_with(|| { n += 1; n }).take(4);
    println!("{}", len_of(counted));
    let taken: Vec<i32> = iter::repeat_with(|| 5).take(2).collect();
    println!("{:?}", taken);

    // OnceWith: double-ended, exact size, Debug before and after
    let mut once = iter::once_with(|| "made");
    println!("{:?} {}", once, once.len());
    println!("{:?}", once.next_back());
    println!("{:?} {}", once, once.len());
    let cloned = iter::once_with(|| 1).clone();
    println!("{:?}", cloned.collect::<Vec<_>>());

    // RepeatWith: Debug, Clone, Copy and fused
    let rw = iter::repeat_with(|| 'x');
    println!("{:?}", rw);
    println!("{:#?}", rw);
    let copy = rw;
    println!("{:?}", copy.take(2).collect::<String>());
    println!("{:?}", rw.take(1).collect::<String>());
    println!("{:?}", fused(iter::repeat_with(|| 1u8).take(3)));

    // FromFn: Debug and Clone
    let mut left = 3;
    let ff = iter::from_fn(move || if left > 0 { left -= 1; Some(left) } else { None });
    println!("{:?}", ff);
    let again = ff.clone();
    println!("{:?} {:?}", ff.collect::<Vec<_>>(), again.collect::<Vec<_>>());

    // StepBy is fused over a fused source
    println!("{:?}", fused(vec![1, 2, 3, 4, 5].into_iter().step_by(2)));

    // Drop impls std writes out
    println!("{}", needs_drop_impl::<std::vec::IntoIter<i32>>());
    println!("{}", needs_drop_impl::<std::collections::LinkedList<i32>>());
    println!("{}", needs_drop_impl::<std::ffi::CString>());
    println!("{}", needs_drop_impl::<std::io::BufWriter<Vec<u8>>>());
}
