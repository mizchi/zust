use std::collections::HashMap;
fn main() {
    let v: Vec<Vec<u8>> = vec![vec![1], vec![2, 3]];
    println!("{:?}", v.iter().flat_map(|x| x).collect::<Vec<&u8>>());
    let v = vec![(0u8, vec![1u8]), (1, vec![2, 3])];
    println!("{:?}", v.iter().flat_map(|(_, x)| x).collect::<Vec<&u8>>());
    let v: Vec<Option<u32>> = vec![Some(1), None, Some(3)];
    println!("{:?}", v.iter().flatten().collect::<Vec<_>>());
    println!("{:?}", v.iter().flat_map(|x| x).collect::<Vec<_>>());
    let m: HashMap<u8, HashMap<u8, u8>> = HashMap::from([(1, HashMap::from([(2, 3)]))]);
    println!("{}", m.get(&1).into_iter().flatten().count());
}
