// `v.as_mut()` and `v.as_ref()` of a Vec passed to a generic fn: the slice's or the Vec's own, by the parameter.
trait Size {
    fn size(&self) -> usize;
}

impl Size for u8 {
    fn size(&self) -> usize {
        *self as usize
    }
}

impl Size for String {
    fn size(&self) -> usize {
        self.len()
    }
}

fn turn<T>(s: &mut [T]) -> usize {
    s.reverse();
    s.len()
}

fn cut<T>(v: &mut Vec<T>) -> usize {
    v.truncate(2);
    v.len()
}

fn first<T>(s: &mut [T]) -> &mut T {
    &mut s[0]
}

fn last<T>(s: &[T]) -> &T {
    &s[s.len() - 1]
}

fn total<T: Size>(s: &[T]) -> usize {
    s.iter().map(|x| x.size()).sum()
}

fn both<A, B>(a: &[A], b: &[B]) -> usize {
    a.len() * 10 + b.len()
}

struct Rows<T> {
    rows: Vec<Vec<T>>,
}

impl<T: Size + Clone> Rows<T> {
    fn turned(&mut self) -> usize {
        self.rows.iter_mut().map(|r| turn(r.as_mut())).sum()
    }
    fn sizes(&self) -> Vec<usize> {
        self.rows.iter().map(|r| total(r.as_ref())).collect()
    }
    fn put(&mut self, x: T) -> usize {
        *first(self.rows[0].as_mut()) = x;
        first(self.rows[0].as_mut()).size() + last(self.rows[1].as_ref()).size()
    }
}

fn bump(v: &mut Vec<u8>) -> &mut u8 {
    first(v.as_mut())
}

fn main() {
    let mut v = vec![1u8, 2, 3];
    println!("{} {:?}", turn(v.as_mut()), v);
    println!("{} {:?}", cut(v.as_mut()), v);
    *bump(&mut v) += 4;
    println!("{} {}", last(v.as_ref()).size(), v[0]);
    let mut open = vec![1, 2];
    println!("{}", turn::<u16>(open.as_mut()));
    let mut boxed = Box::new(vec![String::from("abc"), String::from("d")]);
    println!("{} {}", turn(boxed.as_mut()), last(boxed.as_slice()).size());
    println!("{}", both(open.as_ref(), boxed.as_slice()));
    let mut rows = Rows { rows: vec![vec![String::from("a"), String::from("bc")], vec![String::from("def")]] };
    println!("{} {:?} {}", rows.turned(), rows.sizes(), rows.put(String::from("wxyz")));
}
