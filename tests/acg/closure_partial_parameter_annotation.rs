#[derive(Debug)]
struct Entry(u32);
#[derive(Debug)]
struct Failure;
fn fill(todo: &mut Vec<Result<(Entry, usize), Failure>>, n: usize, entry: Entry) {
    let add = |todo: &mut Vec<_>, next: Entry| {
        if n == 0 {
            todo.push(Ok((next, usize::MAX)));
        } else {
            fill(todo, n - 1, next);
        }
    };
    add(todo, entry);
}
fn main() {
    let mut todo = Vec::new();
    fill(&mut todo, 2, Entry(31));
    println!("{} {}", todo[0].as_ref().unwrap().0.0, todo.len());
}
