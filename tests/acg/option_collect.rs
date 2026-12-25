fn main() {
    let mut visits = 0;
    let words = (0..5).map(|i| {
        visits += 1;
        if i == 2 { None } else { Some("word".to_string()) }
    });
    println!("{:?} {}", words.collect::<Option<String>>(), visits);

    let strings = vec![Some("α".to_string()), Some("β".to_string())];
    let joined: Option<String> = strings.into_iter().collect();
    let chars = vec![Some('x'), Some('🎵')];
    println!("{:?} {:?}", joined, chars.into_iter().collect::<Option<String>>());
    println!("{:?}", std::iter::empty::<Option<char>>().collect::<Option<String>>());

    let boxed: Option<Box<[u8]>> = (0..3u8).map(Some).collect();
    let missing: Option<Vec<u8>> = vec![Some(1u8), None, Some(3u8)].into_iter().collect();
    println!("{:?} {:?}", boxed, missing);
}
