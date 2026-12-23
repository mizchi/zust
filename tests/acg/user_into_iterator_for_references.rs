// A program's own `impl IntoIterator for &'a S` next to `impl IntoIterator for S`: `(&s).into_iter()` and `for x in
// &s` take the reference's impl, and what they give borrows s only where the impl's IntoIter names 'a. Each as rustc.
struct Stack<T> {
    items: Vec<T>,
}

impl<T> IntoIterator for Stack<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a Stack<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

// (an IntoIter that holds nothing of the reference: the struct may move while it lives)
struct Owned {
    items: Vec<i32>,
}

impl<'a> IntoIterator for &'a Owned {
    type Item = i32;
    type IntoIter = std::vec::IntoIter<i32>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.clone().into_iter()
    }
}

struct Boxed {
    items: Vec<i32>,
}

impl<'a> IntoIterator for &'a Boxed {
    type Item = i32;
    type IntoIter = Box<dyn Iterator<Item = i32>>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.items.clone().into_iter().rev())
    }
}

struct Grid {
    cells: Vec<u8>,
    w: usize,
}

impl<'a> IntoIterator for &'a Grid {
    type Item = &'a [u8];
    type IntoIter = std::slice::Chunks<'a, u8>;
    fn into_iter(self) -> Self::IntoIter {
        self.cells.chunks(self.w)
    }
}

fn main() {
    let s = Stack { items: vec![1, 2, 3] };
    let refs: Vec<&i32> = (&s).into_iter().collect();
    let copied: Vec<i32> = (&s).into_iter().copied().collect();
    let mut total = 0;
    for x in &s {
        total += x;
    }
    println!("{:?} {:?} {}", refs, copied, total);
    let n = (&s).into_iter().count();
    let moved = s;
    println!("{} {:?}", n, moved.into_iter().collect::<Vec<_>>());

    let o = Owned { items: vec![4, 5] };
    let it = (&o).into_iter();
    let o2 = o;
    println!("{:?} {}", it.collect::<Vec<_>>(), o2.items.len());

    let b = Boxed { items: vec![6, 7] };
    let it = (&b).into_iter();
    let b2 = b;
    println!("{:?} {}", it.collect::<Vec<_>>(), b2.items.len());

    let g = Grid { cells: vec![1, 2, 3, 4, 5, 6], w: 3 };
    let mut sums = vec![];
    for row in &g {
        sums.push(row.iter().map(|&c| c as u32).sum::<u32>());
    }
    let h = g;
    println!("{:?} {}", sums, h.w);
}
