const BLOCK: usize = 4;

fn change(data: &mut [u32]) {
    let mut fast = [0u32; 2];
    for (i, ([first, rest @ ..], slot)) in data
        .get_mut(..8)
        .unwrap_or(&mut [])
        .as_chunks_mut::<BLOCK>()
        .0
        .iter_mut()
        .zip(&mut fast)
        .enumerate()
    {
        *slot = *first;
        for value in rest {
            *value += i as u32 + 1;
        }
    }
    println!("{:?}", fast);
}

fn main() {
    let mut data = [31, 32, 33, 34, 35, 36, 37, 38];
    change(&mut data);
    println!("{:?}", data);
    let chunks = data.as_chunks::<{ 1 + 2 }>();
    println!("{:?} {:?}", chunks.0.iter().next(), chunks.1);
}
