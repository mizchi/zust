struct RangeFull(u64);

fn span() -> std::ops::RangeFull { .. }

fn pass<T>(value: T) -> T { value }

fn main() {
    let local = RangeFull(4);
    println!("{}", local.0);
    let bytes = [2u8, 5, 8];
    let all = pass(..);
    let nested = Some(span()).unwrap();
    println!("{:?} {:?} {}", &bytes[all], &bytes[nested], std::mem::size_of_val(&all));
}
