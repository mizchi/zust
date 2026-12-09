// A flat_map callback that returns an array (darling's path_to_string: `[Cow::Borrowed("::"), s.into()]` collected
// into a String): the array is gone through by value, as `IntoIterator::into_iter` of it, elements that need drop
// too. Those not taken when the adapter is dropped early are dropped once.
use std::borrow::Cow;

struct Loud(&'static str);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn path_to_string(segments: &[String]) -> String {
    segments
        .iter()
        .enumerate()
        .flat_map(|(i, s)| {
            if i == 0 {
                [Cow::Borrowed(""), s.to_string().into()]
            } else {
                [Cow::Borrowed("::"), s.to_string().into()]
            }
        })
        .collect()
}

fn main() {
    println!("{}", path_to_string(&["a".to_string(), "b".to_string(), "c".to_string()]));
    let v: Vec<i32> = (0..3).flat_map(|i| [i, i * 10]).collect();
    println!("{:?}", v);
    let w: Vec<String> = ["x", "y"].iter().flat_map(|s| [s.to_string(), s.repeat(2)]).collect();
    println!("{:?}", w);
    let names = ["p", "q"];
    let mut it = names.iter().flat_map(|&n| [Loud(n), Loud("second")]);
    let first = it.next().map(|l| l.0);
    println!("first {:?}", first);
    drop(it);
    println!("end");
}
