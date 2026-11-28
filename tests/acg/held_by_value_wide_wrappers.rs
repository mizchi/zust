// Generic wrappers 16 fields wide and 8 deep that hold their parameter only behind a pointer (#388's review):
// whether each holds its parameter by value is found once per struct, parameter and depth, not once per path
// through the fields (16^8 of them). A struct holds itself through a few of them, which is no infinite type
#![allow(dead_code)]

struct L0<T>(*const T);
struct L1<T>(L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>, L0<T>);
struct L2<T>(L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>, L1<T>);
struct L3<T>(L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>, L2<T>);
struct L4<T>(L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>, L3<T>);
struct L5<T>(L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>, L4<T>);
struct L6<T>(L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>, L5<T>);
struct L7<T>(L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>, L6<T>);
struct L8<T>(L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>, L7<T>);

// (each level holds T only behind L0's pointer)
struct Node {
    next: L1<Node>,
    v: u8,
}

fn main() {
    println!("{} {}", std::mem::size_of::<L1<u64>>(), std::mem::size_of::<L2<Node>>());
}
