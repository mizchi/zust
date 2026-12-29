fn id<T>(x: T) -> T { x }

fn main() {
    let id = 1;
    println!("{}", id::<i32>(id));
}
