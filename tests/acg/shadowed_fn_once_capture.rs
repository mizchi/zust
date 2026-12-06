use std::cell::Cell;

fn with<F, R>(f: F) -> R
where
    F: FnOnce(&u32) -> R,
{
    std::thread_local! {
        static CACHED: Cell<Option<u32>> = Cell::new(Some(7));
    }
    let mut f = Some(f);
    let mut f = |v: &u32| -> R {
        let f = f.take().unwrap();
        f(v)
    };
    CACHED
        .try_with(|cell| match cell.take() {
            None => f(&9),
            Some(v) => {
                let out = f(&v);
                cell.set(Some(v));
                out
            }
        })
        .unwrap_or_else(|_| f(&9))
}

fn main() {
    let text = String::from("done");
    let r = with(|v| (text, *v + 1));
    println!("{} {}", r.0, r.1);
}
