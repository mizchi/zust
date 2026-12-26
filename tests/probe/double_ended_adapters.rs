// std's DoubleEndedIterator of Skip, StepBy, Fuse, Inspect, Peekable, Once and OnceWith, and its rfold and nth_back:
// of the prelude's iterators and of a program's own
struct Count(u32, u32);

impl Iterator for Count {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        if self.0 < self.1 {
            self.0 += 1;
            Some(self.0)
        } else {
            None
        }
    }
}

impl DoubleEndedIterator for Count {
    fn next_back(&mut self) -> Option<u32> {
        if self.0 < self.1 {
            self.1 -= 1;
            Some(self.1 + 1)
        } else {
            None
        }
    }
}

struct Stack(Vec<u8>);

impl Iterator for Stack {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        if self.0.is_empty() { None } else { Some(self.0.remove(0)) }
    }
}

impl DoubleEndedIterator for Stack {
    fn next_back(&mut self) -> Option<u8> {
        self.0.pop()
    }
    fn nth_back(&mut self, n: usize) -> Option<u8> {
        println!("own nth_back {}", n);
        let k = self.0.len().checked_sub(n + 1)?;
        self.0.truncate(k + 1);
        self.0.pop()
    }
}

fn last_two<I: DoubleEndedIterator + ExactSizeIterator>(it: I) -> Vec<I::Item> {
    it.skip(1).rev().take(2).collect()
}

fn digits<I: DoubleEndedIterator<Item = u8>>(it: I) -> u32 {
    it.rfold(0, |a, x| a * 10 + x as u32)
}

fn main() {
    let v: Vec<u64> = vec![1, 2, 3, 4, 5];
    for (i, d) in v.iter().enumerate().skip(2).rev() {
        println!("{} {}", i, d);
    }
    let mut it = v.iter().skip(4);
    println!("{:?} {:?}", it.next_back(), it.next_back());
    println!("{:?}", v.iter().zip(v.iter().skip(1)).rev().collect::<Vec<_>>());
    let w: Vec<i32> = (1..=10).collect();
    for step in 1..5 {
        for skip in 0..3 {
            let a: Vec<i32> = w.iter().copied().skip(skip).step_by(step).rev().collect();
            let mut it = w.iter().copied().step_by(step);
            let f = it.next();
            let b = it.next_back();
            println!("{} {} {:?} {:?} {:?} {:?}", step, skip, a, f, b, it.collect::<Vec<_>>());
        }
    }
    println!("{:?}", (0..10).step_by(4).rev().collect::<Vec<_>>());
    let mut seen = Vec::new();
    let c: Vec<i32> = w.iter().copied().inspect(|x| seen.push(*x)).rev().take(3).collect();
    println!("{:?} {:?}", c, seen);
    let mut f = w.iter().fuse();
    println!("{:?} {:?}", f.next_back(), f.rfold(0, |a, x| a + x));
    let mut p = w.iter().peekable();
    println!("{:?}", p.peek());
    println!("{:?}", p.next_back());
    println!("{:?}", p.rev().collect::<Vec<_>>());
    let mut q = [1].iter().peekable();
    let a = q.peek().copied();
    let b = q.next_back();
    println!("{:?} {:?} {:?}", a, b, q.next());
    println!("{:?}", std::iter::once(3).rev().collect::<Vec<_>>());
    println!("{:?}", std::iter::once_with(|| 4).rev().collect::<Vec<_>>());
    println!("{:?}", last_two(vec![1, 2, 3, 4].into_iter()));
    println!("{:?}", last_two("abcd".chars().collect::<Vec<_>>().into_iter()));
    let bytes = [5u8, 6, 7, 8];
    println!("{}", bytes.iter().rfold(0u32, |a, &x| a * 10 + x as u32));
    println!("{}", bytes.iter().skip(2).rfold(0u32, |a, &x| a * 10 + x as u32));
    println!("{}", (1..4).rfold(0, |a, x| a * 10 + x));
    println!("{}", digits(vec![1u8, 2, 3].into_iter()));
    println!("{}", digits(bytes.iter().copied()));
    let pairs = vec![(1, 'a'), (2, 'b')];
    println!("{:?}", pairs.iter().map(|&(n, c)| (c, n)).rfold(Vec::new(), |mut a, x| { a.push(x); a }));
    println!("{}", "abc".chars().rfold(String::new(), |mut a, c| { a.push(c); a }));
    println!("{:?} {:?}", bytes.iter().nth_back(1), bytes.iter().skip(1).rev().nth_back(0));
    println!("{}", Count(0, 4).rfold(0, |a, x| a * 10 + x));
    let mut n = Count(0, 6);
    let x = n.nth_back(1);
    let y = n.next();
    println!("{:?} {:?} {:?}", x, y, n.nth_back(5));
    let mut s = Stack(vec![1, 2, 3, 4]);
    let x = s.nth_back(2);
    println!("{:?} {:?}", x, s.next_back());
    println!("{}", Stack(vec![1, 2]).rfold(0, |a, x| a * 10 + x));
}
