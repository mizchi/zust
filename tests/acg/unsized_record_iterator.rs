struct Units<T: ?Sized>(T);

impl Units<[u16]> {
    fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().map(|value| u32::from(*value) + 1)
    }
}

fn main() {
    let units = Units([2u16, 4, 6]);
    let view: &Units<[u16]> = &units;
    let mut sum = 0;
    for (index, value) in view.iter().enumerate() {
        sum += (index as u32 + 1) * value;
    }
    println!("{}", sum);
}
