// std's methods named by a type's path, called and as values: a Display type's `to_string` and a Clone type's
// `to_owned` (std's blanket impls, which no fn of the program's gives), `str::parse` with its FromStr inferred, a type
// parameter's `U::from` into std's types, VecDeque's ranges and binary searches, str's methods through a program's
// Deref to a String, and BufRead's `lines` of a temporary `&[u8]`
use std::collections::VecDeque;
use std::fmt;
use std::io::BufRead;
use std::ops::Deref;

#[derive(Clone, Debug, PartialEq)]
struct Id(u32);

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

#[derive(Debug, PartialEq)]
enum Cmd {
    Add(i64),
    Reset,
}

impl std::str::FromStr for Cmd {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.split_once(' ') {
            Some(("add", n)) => n.parse().map(Cmd::Add).map_err(|e: std::num::ParseIntError| e.to_string()),
            None if s == "reset" => Ok(Cmd::Reset),
            _ => Err(format!("bad: {s}")),
        }
    }
}

fn conv<T, U: From<T>>(xs: Vec<T>) -> Vec<U> {
    xs.into_iter().map(U::from).collect()
}

struct Name(String);

impl Deref for Name {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}

fn main() {
    let ids = vec![Id(1), Id(2)];
    let shown: Vec<String> = ids.iter().map(Id::to_string).collect();
    let owned: Vec<Id> = ids.iter().map(Id::to_owned).collect();
    let strs: Vec<String> = vec![String::from("s")].iter().map(String::to_string).collect();
    let mapped: Vec<String> = ids.iter().cloned().map(|i| Id::to_string(&i)).collect();
    let copies: Vec<Id> = ids.iter().map(|i| Id::to_owned(i)).collect();
    println!("{:?} {:?} {:?} {:?} {:?}", shown, owned, strs, mapped, copies);
    println!("{} {:?} {}", Id::to_string(&ids[0]), <Id as ToOwned>::to_owned(&ids[1]), <Id as ToString>::to_string(&ids[1]));

    let cmds: Vec<Result<Cmd, String>> = ["add 5", "reset", "mul 2"].into_iter().map(str::parse).collect();
    let nums: Result<Vec<u64>, _> = "3 4".split(' ').map(str::parse).collect();
    println!("{:?} {:?}", cmds, nums);

    let names: Vec<String> = conv(vec!["a", "b"]);
    let wide: Vec<f64> = conv(vec![1.5f32]);
    let big: Vec<i64> = conv(vec![-3i32]);
    println!("{:?} {:?} {:?}", names, wide, big);

    let mut q: VecDeque<i32> = VecDeque::new();
    for i in [5, 7, 9] {
        q.push_back(i);
    }
    for i in [3, 1] {
        q.push_front(i);
    }
    println!("{:?} {:?} {:?} {:?} {}", q.binary_search(&7), q.binary_search(&4), q.binary_search_by(|x| x.cmp(&1)), q.binary_search_by_key(&18, |x| x * 2), q.partition_point(|&x| x < 8));
    let middle: Vec<i32> = q.range(1..4).copied().collect();
    for x in q.range_mut(..2) {
        *x *= 10;
    }
    let back: Vec<&i32> = q.range(2..).rev().collect();
    println!("{:?} {:?} {:?} {}", middle, q, back, q.range(..=1).len());

    let n = Name(String::from("bob"));
    println!("{} {} {} {}", n.to_uppercase(), n.trim_start_matches('b'), n.len(), n.contains("ob"));

    let lines: Vec<String> = "m\nn".as_bytes().lines().map(Result::unwrap).collect();
    let count = String::from("a\nb\nc").as_bytes().lines().count();
    println!("{:?} {}", lines, count);
}
