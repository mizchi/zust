fn len(s: &str) -> usize { s.len() }

fn check(i: i32) -> (bool, usize, usize) {
    let flags = vec![{ let x = i; let f = |y: i32| y == x; f(1) }];
    let lens = vec![len(&({ let u = String::from("hé"); u })[..]), 0];
    let repeated = vec![len(&({ let u = String::from("rust"); u })[1..]); { let n = 2; n }];
    (flags[0], lens[0], repeated[1])
}
fn main() { println!("{:?} {:?}", check(1), check(2)); }
