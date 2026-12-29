fn id<T>(x: T) -> T { x }
fn apply(f: fn(i32) -> i32) -> i32 { f(3) }

fn main() {
    let id = 1;
    println!("{} {}", apply(id::<i32>), id);
}
