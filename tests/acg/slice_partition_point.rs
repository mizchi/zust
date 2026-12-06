struct Entry(u8);

fn main() {
    let empty: [Entry; 0] = [];
    let array = [Entry(2), Entry(5), Entry(5), Entry(9)];
    let vec = vec![Entry(9), Entry(7), Entry(5), Entry(1)];
    let slice: &[Entry] = &array;
    println!("{} {} {}", empty.partition_point(|item| item.0 > 0),
        slice.partition_point(|item| item.0 < 2), array.partition_point(|item| item.0 <= 5));
    println!("{} {}", vec.partition_point(|item| item.0 > 3), vec.partition_point(|item| item.0 > 0));
}
