struct Values<'a> {
    items: Vec<&'a mut u8>,
}

fn main() {
    let mut value = 1;
    let mut values = Values { items: vec![&mut value] };
    let (picked, _): (Vec<&mut u8>, Vec<&mut u8>) = values.items.drain(..).partition(|_| true);
    value = 2;
    println!("{} {value}", picked[0]);
}
