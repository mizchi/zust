// A closure passed for a type parameter the result does not name (`eq: impl FnMut(&T) -> bool` of
// `fn get(&self, ..) -> Option<&T>`): what it borrows does not reach the result, which may be bound to a local and
// returned (hashbrown's raw_entry.rs `search` / `insert_with_hasher`). Also `let &mut (ref mut k, ref mut v) = call();`
// borrows through the reference the call returns, not the temporary that holds it.
struct Table<T> {
    v: Vec<T>,
}

impl<T> Table<T> {
    fn get(&self, _h: u64, mut eq: impl FnMut(&T) -> bool) -> Option<&T> {
        for x in self.v.iter() {
            if eq(x) {
                return Some(x);
            }
        }
        None
    }
    fn insert_entry(&mut self, _h: u64, value: T, _hasher: impl Fn(&T) -> u64) -> &mut T {
        self.v.push(value);
        self.v.last_mut().unwrap()
    }
}

struct Map<K, V> {
    table: Table<(K, V)>,
}

struct Builder<'a, K, V> {
    map: &'a Map<K, V>,
}

impl<'a, K, V> Builder<'a, K, V> {
    fn search<F>(self, hash: u64, mut is_match: F) -> Option<(&'a K, &'a V)>
    where
        F: FnMut(&K) -> bool,
    {
        match self.map.table.get(hash, |(k, _)| is_match(k)) {
            Some((key, value)) => Some((key, value)),
            None => None,
        }
    }
}

struct Vacant<'a, K, V> {
    table: &'a mut Table<(K, V)>,
}

impl<'a, K, V> Vacant<'a, K, V> {
    fn insert_with_hasher<H>(self, hash: u64, key: K, value: V, hasher: H) -> (&'a mut K, &'a mut V)
    where
        H: Fn(&K) -> u64,
    {
        let &mut (ref mut k, ref mut v) = self.table.insert_entry(hash, (key, value), |x| hasher(&x.0));
        (k, v)
    }
}

fn find<'a, F: FnMut(&u32) -> bool>(t: &'a Table<u32>, mut is_match: F) -> Option<&'a u32> {
    let r = t.get(0, |k| is_match(k));
    r
}

fn last_first<'a>(v: &'a mut Vec<(u8, u8)>) -> &'a mut u8 {
    let &mut (ref mut k, _) = v.last_mut().unwrap();
    k
}

fn main() {
    let m = Map { table: Table { v: vec![(1u32, 10u32), (2, 20)] } };
    println!("{:?}", Builder { map: &m }.search(0, |k| *k == 2));
    println!("{:?}", Builder { map: &m }.search(0, |k| *k == 3));

    let mut t = Table { v: Vec::new() };
    let (k, val) = Vacant { table: &mut t }.insert_with_hasher(0, 5u8, 6u8, |k| *k as u64);
    *k += 1;
    *val += 1;
    println!("{:?}", t.v);

    let r;
    {
        let s = String::from("ab");
        let n = Table { v: vec![1u32, 2, 3] };
        r = find(&n, |x| *x == s.len() as u32).copied();
    }
    println!("{:?}", r);

    let mut v = vec![(1u8, 2u8)];
    *last_first(&mut v) += 10;
    println!("{:?}", v);
}
