use std::ops::Index;

#[derive(Copy, Clone)]
struct Space(u32);
#[derive(Copy, Clone)]
enum SpaceId { Data = 1 }

impl Index<SpaceId> for [Space; 3] {
    type Output = Space;
    fn index(&self, id: SpaceId) -> &Space {
        &self.as_slice()[id as usize]
    }
}

struct Values<T>([T; 32]);

impl<T> Index<usize> for Values<T> {
    type Output = T;
    fn index(&self, slot: usize) -> &T {
        self.0.index(slot)
    }
}

fn main() {
    let mut spaces = [Space(1), Space(7), Space(2)];
    let values = Values([42; 32]);
    assert_eq!(spaces.index(SpaceId::Data).0, 7);
    assert_eq!(spaces.index(0usize).0, 1);
    assert_eq!(spaces.index(0usize..2).len(), 2);
    std::ops::IndexMut::index_mut(&mut spaces as &mut [Space], 0usize).0 = 12;
    assert_eq!(spaces[0usize].0, 12);
    assert_eq!(values[12], 42);
    println!("{} {}", spaces.index(SpaceId::Data).0, values[12]);
}
