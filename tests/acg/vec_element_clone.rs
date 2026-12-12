struct Key(u32);

impl Clone for Key {
    fn clone(&self) -> Self {
        Key(self.0 + 1)
    }
}

impl Key {
    fn clone(&self) -> u32 {
        self.0
    }
}

fn main() {
    let key = Key(41);
    let other = Key(10);
    let refs = vec![&key];
    let mut refs = refs.clone();
    assert!(std::ptr::eq(refs[0], &key));
    refs.resize(3, &other);
    assert!(std::ptr::eq(refs[1], &other));
    refs.extend_from_within(..1);
    assert!(std::ptr::eq(refs[3], &key));
    refs.fill(&key);
    assert!(std::ptr::eq(refs[1], &key));
    let repeated = vec![&other; 2];
    assert!(std::ptr::eq(repeated[0], &other));

    let owned = vec![Key(key.clone())];
    let mut owned = owned.clone();
    assert_eq!(owned[0].0, 42);
    owned.extend_from_slice(&[Key(9)]);
    assert_eq!(owned[1].0, 10);
    owned.extend_from_within(0..1);
    assert_eq!(owned[2].0, 43);
}
