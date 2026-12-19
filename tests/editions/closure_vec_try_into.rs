use std::convert::TryInto;

struct Item(u8);

fn main() {
    let items = vec![Item(7)];
    let take = || -> [Item; 1] {
        match items.try_into() {
            Ok(array) => array,
            Err(_) => panic!("wrong length"),
        }
    };
    println!("{}", take()[0].0);
}
