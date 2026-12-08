// A closure in the arguments of a `format_args!` inside `format!` (anstream's `println!` with a closure argument):
// the arguments read again for the inner call are at the call's own place, where inference typed the closure. And a
// macro's expansion of an iterator chain, written with blanks between its tokens (`v  .  iter  ()  .  sum  ()`), is
// still seen as one by the prelude's selection
macro_rules! twice {
    ($($arg:tt)*) => {{
        let s = format!("{}", format_args!($($arg)*));
        println!("{}", s);
    }};
}

macro_rules! total {
    ($($arg:tt)*) => {{
        let s: i32 = $($arg)*;
        s
    }};
}

fn main() {
    let s = format!("{}", format_args!("{:?}", Some(1).map(|x| x + 1)));
    println!("{}", s);
    let v = vec![1, 2, 3];
    twice!("{:?} {}", Some(2).map(|x| x * 10), v.iter().map(|x| x + 1).sum::<i32>());
    let k = 5;
    twice!("{}", (0..3).map(|i| i + k).fold(String::new(), |a, i| format!("{a}{i}")));
    println!("{} {}", total!(v.iter().sum()), total!((1..4).map(|x| x * x).sum::<i32>()));
}
