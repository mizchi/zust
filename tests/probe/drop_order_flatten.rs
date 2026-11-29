// flatten / flat_map over Vecs, dropped before the end: the rest of the outer iterator, then the inner Vec's elements
// not taken, first to last, as std's (#446)
struct P(u8);
impl Drop for P {
    fn drop(&mut self) {
        print!("{} ", self.0);
    }
}

fn main() {
    {
        let mut f = vec![vec![P(1), P(2), P(3)], vec![P(4)]].into_iter().flatten();
        f.next();
        print!("/ ");
    }
    println!("| flatten");
    {
        let mut f = vec![1u8, 4].into_iter().flat_map(|i| vec![P(i), P(i + 1), P(i + 2)]);
        f.next();
        print!("/ ");
    }
    println!("| flat_map");
    {
        let f = vec![vec![P(1), P(2)], vec![P(3)]].into_iter().flatten();
        let n = f.count();
        print!("/ {} ", n);
    }
    println!("| flatten all");
    {
        let mut f = vec![Some(P(1)), None, Some(P(2))].into_iter().flatten();
        f.next();
        print!("/ ");
    }
    println!("| flatten Option");
    {
        let mut f = (1u8..4).flat_map(|i| vec![P(i), P(i + 10)]);
        f.next();
        f.next();
        f.next();
        print!("/ ");
    }
    println!("| flat_map over a range");
}
