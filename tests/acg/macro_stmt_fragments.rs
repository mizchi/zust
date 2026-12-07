macro_rules! tap {
    ($($stmt:stmt)*) => {{ $($stmt)*; }};
}
macro_rules! pick {
    ($value:expr, $stmt:stmt) => { pick!($value, $stmt, ()); };
    ($value:expr, $stmt:stmt, $other:stmt) => {{
        if $value { $stmt } else { $other }
    }};
}
macro_rules! declaration {
    ($stmt:stmt => $value:expr) => {{ let _ = stringify!($stmt); $value }};
}
macro_rules! definition {
    ($stmt:stmt;) => {{ let _ = stringify!($stmt); 11 }};
}
fn main() {
    let mut steps = 0;
    tap! {
        steps += 1;
        if steps == 1 { steps += 2; }
        steps += 3;
        fn increment(x: u8) -> u8 { x + 1 }
        let x = increment(5);
        steps += x;
    }
    pick!(true, steps *= 2);
    pick!(false, steps += 100);
    println!("{steps}");
    println!("{} {}", declaration!(let _unused => 5), declaration!(let _typed: u8 => 9));
    println!("{}", definition!(macro_rules! inner { () => {} };));
}
