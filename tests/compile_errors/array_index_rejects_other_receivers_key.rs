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
    let spaces = [Space(1), Space(7), Space(2)];
    let values = Values([42; 32]);
    assert_eq!(spaces.index(SpaceId::Data).0, 7);
    let _ = values.0.index(SpaceId::Data);
    println!("{} {}", spaces.index(SpaceId::Data).0, values[12]);
}
