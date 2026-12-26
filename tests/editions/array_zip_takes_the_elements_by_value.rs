// exr's `group.iter().zip(decoded)` with `decoded: [Vec<u16>; 3]`: an array given to `zip` (an `IntoIterator`
// argument) or to `IntoIterator::into_iter` yields its elements by value at every edition. Only the method call
// `array.into_iter()` before 2021 is the slice's, by reference
fn main() {
    let group = [0usize, 2, 1];
    let mut samples: Vec<Vec<u16>> = vec![vec![]; 3];
    let decoded: [Vec<u16>; 3] = std::array::from_fn(|i| vec![i as u16; 2]);
    for (&channel, channel_samples) in group.iter().zip(decoded) {
        samples[channel] = channel_samples;
    }
    println!("{:?}", samples);
    let more: [Vec<u16>; 2] = [vec![1], vec![2]];
    let mut out: Vec<Vec<u16>> = vec![];
    for (i, v) in [0, 1].iter().zip(more) {
        let w: Vec<u16> = v;
        out.push(w);
        let _ = i;
    }
    let owned: Vec<String> = IntoIterator::into_iter([String::from("a"), String::from("b")]).collect();
    println!("{:?} {:?}", out, owned);
    // (`&u8`s before 2021, `u8`s from 2021)
    let firsts: Vec<String> = [1u8, 2].into_iter().map(|x| x.to_string()).collect();
    println!("{:?}", firsts);
}
