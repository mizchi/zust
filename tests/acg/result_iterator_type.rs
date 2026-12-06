use std::option::Iter as OptionIter;
use std::result::Iter as ResultIter;

trait Origin {
    fn origin(&self) -> u8;
}
impl<'a, T> Origin for OptionIter<'a, T> {
    fn origin(&self) -> u8 { 1 }
}
impl<'a, T> Origin for ResultIter<'a, T> {
    fn origin(&self) -> u8 { 2 }
}
impl<'a, T> Origin for std::slice::Iter<'a, T> {
    fn origin(&self) -> u8 { 3 }
}

struct Item(u8);

fn main() {
    let value: Result<Item, u8> = Ok(Item(7));
    let error: Result<Item, u8> = Err(3);
    let option = Some(Item(4));
    let array = [Item(9)];
    let mut iter = value.iter();
    let mut cloned = iter.clone();
    println!("{} {} {} {} {:?}", iter.origin(), option.iter().origin(), array.iter().origin(), iter.len(), iter.size_hint());
    println!("{} {} {} {}", iter.next_back().unwrap().0, iter.next().is_none(), cloned.next().unwrap().0, error.iter().len());
}
