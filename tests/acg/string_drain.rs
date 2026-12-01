// String::drain: the range's chars as an iterator (as_str, next, next_back, rev), the string without them; the type
// as `std::string::Drain<'_>` (itertools' PeekingNext for ::alloc::string::Drain)

fn first_word(d: &mut std::string::Drain<'_>) -> String {
    d.take_while(|c| *c != ' ').collect()
}
fn main() {
    let mut s = String::from("hello world");
    let mut d = s.drain(..5);
    println!("{}", d.as_str());
    let c = d.next();
    let rest: String = d.collect();
    println!("{:?} {} [{}]", c, rest, s);
    let mut t = String::from("añb€c déf");
    {
        let mut d = t.drain(1..=6);
        println!("{:?} {:?} {}", d.next_back(), d.next(), d.as_str());
    }
    println!("{}", t);
    let mut u = String::from("ab cd ef");
    let mut d = u.drain(3..);
    println!("{}", first_word(&mut d));
    drop(d);
    let all: String = u.drain(..).rev().collect();
    println!("[{}] [{}]", all, u);
}
