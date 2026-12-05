struct List([u8; 2]);

impl<'a> IntoIterator for &'a List {
    type Item = &'a u8;
    type IntoIter = std::slice::Iter<'a, u8>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut List {
    type Item = &'a mut u8;
    type IntoIter = std::slice::IterMut<'a, u8>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

fn main() {
    let mut items = List([3, 5]);
    for item in &mut items {
        *item += 1;
    }
    let borrowed = &mut items;
    for item in borrowed {
        *item *= 2;
    }
    let mut total = 0u8;
    for item in &items {
        total += *item;
    }
    println!("{total}");
}
