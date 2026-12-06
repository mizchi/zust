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

struct Guard(u32);

impl Drop for Guard {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn take(choice: Choice<&Guard, &Guard>) {
    let (name, guard) = match choice {
        Choice::First(value) => ("first", value),
        Choice::Second(value) => ("second", value),
    };
    println!("take {name} {}", guard.0);
}

fn main() {
    let mut count = 0;
    println!("{:?} {:?}", called(true, &mut count), called(false, &mut count));
    println!("{count} {:?} {:?}", result(false, 4), result(true, 9));

    let _value = 8;
    take((if let Some(_value) = {
        println!("choose");
        Some(17)
    } {
        Choice::First
    } else {
        Choice::Second
    })(&Guard(_value)));
}
