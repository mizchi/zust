// Edition 2018: a closure captures `self` whole (`&mut self`, or `&self`), and what it gives of the `&'a [u8]` in there
// lives as long as 'a ("cannot return a reference .." before; ttf-parser's tables)
struct Table<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Table<'a> {
    fn get(&self, t: Option<usize>) -> Option<&'a u8> {
        t.map(|t| {
            let e = t + 1;
            self.data.get(e).unwrap()
        })
    }

    fn get_mut(&mut self, t: Option<usize>) -> Option<&'a u8> {
        t.map(|t| {
            let e = t + 1;
            self.data.get(e).unwrap()
        })
    }

    fn index(&self, t: Option<usize>) -> Option<&'a u8> {
        t.map(|t| {
            let e = t + 1;
            &self.data[e]
        })
    }

    fn index_mut(&mut self, t: Option<usize>) -> Option<&'a u8> {
        t.map(|t| {
            let e = t + 1;
            &self.data[e]
        })
    }

    fn whole(&mut self, t: Option<usize>) -> Option<(&'a [u8], usize)> {
        t.map(|t| (self.data, t))
    }
}

impl<'a> Iterator for Table<'a> {
    type Item = Result<&'a u8, String>;
    fn next(&mut self) -> Option<Self::Item> {
        let at = self.at;
        self.at += 1;
        if at > self.data.len() {
            return None;
        }
        Some(at).map(|at| Ok(self.data.get(at).ok_or("past the end".to_string())?))
    }
}

fn main() {
    let data = [1u8, 2, 3];
    let (a, b, c, d, e, all);
    {
        let mut t = Table { data: &data, at: 0 };
        a = t.get(Some(0));
        b = t.get_mut(Some(1));
        c = t.index(Some(1));
        d = t.index_mut(Some(0));
        e = t.whole(Some(7));
        all = t.collect::<Vec<_>>();
    }
    println!("{:?} {:?} {:?} {:?} {:?}", a, b, c, d, e);
    println!("{:?}", all);
}
