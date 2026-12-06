// An `async fn`'s future borrows what its reference arguments borrow (E0505 in rustc)
async fn show(s: &String) -> usize { s.len() }
fn main() {
    let s = String::from("hi");
    let f = show(&s);
    drop(s);
    let _ = f;
}
