use std::iter::{repeat_n, RepeatN};

#[derive(Debug)]
struct Ticket(u32);

impl Clone for Ticket {
    fn clone(&self) -> Self {
        Ticket(self.0 + 1)
    }
}

fn main() {
    let mut tickets = repeat_n(Ticket(10), 4);
    assert_eq!(tickets.len(), 4);
    assert_eq!(tickets.next_back().unwrap().0, 11);
    assert_eq!(tickets.nth(1).unwrap().0, 11);
    assert_eq!(tickets.last().unwrap().0, 10);

    let mut empty = repeat_n(Ticket(5), 0);
    assert!(empty.next().is_none());
    assert!(empty.next_back().is_none());
    let default = RepeatN::<Ticket>::default();
    assert_eq!(default.count(), 0);
}
