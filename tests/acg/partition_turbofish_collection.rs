// `partition::<Vec<_>, _>` writes the collection; a later use gives its element (hyper-util's dns.rs)
struct Addrs {
    v: Vec<u32>,
}

impl Addrs {
    fn split(self, even: bool) -> (Vec<u32>, Vec<u32>) {
        let (a, b) = self.v.into_iter().partition::<Vec<_>, _>(|x| (x % 2 == 0) == even);
        (a, b)
    }
}

trait Other {
    type Item;
}

struct Numbers(u64);

impl Other for Numbers {
    type Item = u8;
}

impl Iterator for Numbers {
    type Item = u64;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0 == 0 {
            return None;
        }
        let value = self.0;
        self.0 -= 1;
        Some(value)
    }
}

fn main() {
    println!("{:?}", Addrs { v: vec![1, 2, 3, 4] }.split(true));
    let v = vec![5u32, 1, 7, 2];
    let (big, small) = v.iter().copied().partition::<Vec<u32>, _>(|x| *x > 4);
    println!("{:?} {:?}", big, small);
    let (e, o): (Vec<i32>, Vec<i32>) = (1..7).partition(|x| x % 2 == 0);
    println!("{:?} {:?}", e, o);

    let (above_two, others): (Vec<_>, Vec<_>) = v
        .iter()
        .filter_map(|value| Some((value, value)))
        .partition(|(value, _)| **value > 2);
    assert_eq!((*above_two[0].0, *above_two[1].1), (5, 7));
    assert_eq!((*others[0].0, *others[1].1), (1, 2));

    let (numbers, rest) = Numbers(2).partition::<Vec<_>, _>(|_| true);
    assert_eq!(numbers.len(), 2);
    assert_eq!(std::mem::size_of_val(&numbers[0]), 8);
    assert!(rest.is_empty());
}
