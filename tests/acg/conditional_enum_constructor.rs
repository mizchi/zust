#[derive(Debug)]
enum Choice<T, E> {
    First(T),
    Second(E),
}

fn called(condition: bool, count: &mut u32) -> Choice<u32, u32> {
    (if {
        *count += 1;
        condition
    } {
        Choice::First
    } else {
        Choice::Second
    })({
        let previous = *count;
        *count += 10;
        previous
    })
}

fn result(error: bool, value: u32) -> Result<u32, u32> {
    (if error { Err } else { Ok })(value)
}

fn main() {
    let mut count = 0;
    println!("{:?} {:?}", called(true, &mut count), called(false, &mut count));
    println!("{count} {:?} {:?}", result(false, 4), result(true, 9));
}
