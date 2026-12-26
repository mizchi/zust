// `times.contains(&0.0)` of an immutable `Box<[f64]>` calls the slice's own `contains`, not a `&mut self` one of the
// name that a blanket impl over iterators gives (itertools' `Itertools::contains` in criterion's analysis), whether or
// not that trait is in scope
mod ext {
    pub trait Ext: Iterator {
        fn contains<Q>(&mut self, query: &Q) -> bool
        where
            Self: Sized,
            Self::Item: PartialEq<Q>,
        {
            self.any(|x| x == *query)
        }
    }
    impl<T: Iterator + ?Sized> Ext for T {}
}

mod other {
    use crate::ext::Ext;
    pub fn has(v: &[u8], x: u8) -> bool {
        v.iter().copied().contains(&x)
    }
    pub fn boxed_has(times: Box<[f64]>) -> bool {
        times.contains(&0.5)
    }
}

fn run(load: Option<Vec<f64>>) {
    let (mode, times);
    if let Some(v) = load {
        mode = 0u8;
        times = v.into_boxed_slice();
    } else {
        mode = 1;
        times = vec![0.5, 0.0].into_boxed_slice();
    }
    let shown = &times;
    if times.contains(&0.0) {
        println!("{mode}: zero in {}", shown.len());
        return;
    }
    println!("{mode}: {}", times.iter().sum::<f64>());
}

fn main() {
    run(None);
    run(Some(vec![3.0]));
    println!("{} {}", other::has(&[1, 2], 2), other::boxed_has(vec![0.5].into_boxed_slice()));
}
