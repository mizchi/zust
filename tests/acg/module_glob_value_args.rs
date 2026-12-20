#![allow(dead_code)]
#[derive(Debug)]
enum T {
    A,
    B,
}
use T::*;
#[derive(Debug)]
enum Tok {
    Num(i64),
    Id(String),
}
use Tok::*;
fn main() {
    println!("{:?} {:?}", A, B);
    let s = format!("{:?}", A);
    println!("{}", s);
    let t: Vec<Tok> = vec![1, 2].into_iter().map(Num).collect();
    println!("{t:?}");
    let w = "12";
    let t = w.parse().map(Num).unwrap_or_else(|_| Id(w.into()));
    println!("{t:?}");
}
