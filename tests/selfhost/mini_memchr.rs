// A stand-in for the memchr crate in the self-host bundle (tests/selfhost/build_compiler.py): the functions zustc's own
// sources call, with memchr's results, by plain loops.
pub fn memchr(n: u8, h: &[u8]) -> Option<usize> {
    h.iter().position(|&b| b == n)
}
pub fn memrchr(n: u8, h: &[u8]) -> Option<usize> {
    h.iter().rposition(|&b| b == n)
}
pub struct Iter<'h> {
    n: u8,
    h: &'h [u8],
    pos: usize,
}
impl<'h> Iterator for Iter<'h> {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        while self.pos < self.h.len() {
            let i = self.pos;
            self.pos += 1;
            if self.h[i] == self.n {
                return Some(i);
            }
        }
        None
    }
}
pub fn memchr_iter<'h>(n: u8, h: &'h [u8]) -> Iter<'h> {
    Iter { n, h, pos: 0 }
}
pub fn memchr2(a: u8, b: u8, h: &[u8]) -> Option<usize> {
    memchr2_iter(a, b, h).next()
}
pub fn memchr3(a: u8, b: u8, c: u8, h: &[u8]) -> Option<usize> {
    memchr3_iter(a, b, c, h).next()
}
pub struct Iter2<'h> {
    a: u8,
    b: u8,
    c: u8,
    h: &'h [u8],
    pos: usize,
}
impl<'h> Iterator for Iter2<'h> {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        while self.pos < self.h.len() {
            let i = self.pos;
            self.pos += 1;
            if self.h[i] == self.a || self.h[i] == self.b || self.h[i] == self.c {
                return Some(i);
            }
        }
        None
    }
}
pub fn memchr2_iter<'h>(a: u8, b: u8, h: &'h [u8]) -> Iter2<'h> {
    memchr3_iter(a, b, b, h)
}
pub fn memchr3_iter<'h>(a: u8, b: u8, c: u8, h: &'h [u8]) -> Iter2<'h> {
    Iter2 { a, b, c, h, pos: 0 }
}
pub mod memmem {
    pub fn find(h: &[u8], n: &[u8]) -> Option<usize> {
        if n.len() > h.len() {
            return None;
        }
        let mut i = 0;
        while i + n.len() <= h.len() {
            if &h[i..i + n.len()] == n {
                return Some(i);
            }
            i += 1;
        }
        None
    }
    pub fn rfind(h: &[u8], n: &[u8]) -> Option<usize> {
        if n.len() > h.len() {
            return None;
        }
        let mut i = h.len() - n.len() + 1;
        while i > 0 {
            i -= 1;
            if &h[i..i + n.len()] == n {
                return Some(i);
            }
        }
        None
    }
    pub struct FindIter<'h, 'n> {
        h: &'h [u8],
        n: &'n [u8],
        pos: usize,
    }
    impl<'h, 'n> Iterator for FindIter<'h, 'n> {
        type Item = usize;
        fn next(&mut self) -> Option<usize> {
            if self.pos > self.h.len() {
                return None;
            }
            let i = self.pos + find(&self.h[self.pos..], self.n)?;
            self.pos = i + if self.n.is_empty() { 1 } else { self.n.len() };
            Some(i)
        }
    }
    pub fn find_iter<'h, 'n, N: 'n + ?Sized + AsRef<[u8]>>(h: &'h [u8], n: &'n N) -> FindIter<'h, 'n> {
        FindIter { h, n: n.as_ref(), pos: 0 }
    }
    #[derive(Clone, Debug)]
    pub struct Finder<'n> {
        n: &'n [u8],
    }
    impl<'n> Finder<'n> {
        pub fn new<B: ?Sized + AsRef<[u8]>>(n: &'n B) -> Finder<'n> {
            Finder { n: n.as_ref() }
        }
        pub fn needle(&self) -> &[u8] {
            self.n
        }
        pub fn find(&self, h: &[u8]) -> Option<usize> {
            find(h, self.n)
        }
        pub fn find_iter<'a, 'h>(&'a self, h: &'h [u8]) -> FindIter<'h, 'a> {
            FindIter { h, n: self.n, pos: 0 }
        }
    }
}
