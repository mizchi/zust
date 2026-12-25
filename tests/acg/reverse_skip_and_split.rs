fn main() {
    let words = ["a", "b", "c", "d"];
    let mut tail = words.iter().skip(1);
    println!("{:?} {:?} {:?} {:?}", tail.next_back(), tail.next(), tail.next_back(), tail.next());
    println!("{:?}", words.iter().skip(2).rev().collect::<Vec<_>>());
    println!("{:?}", (0..5).skip(usize::MAX).next_back());

    let mut pieces = "🍎αβ🍎水🍎b🍎".split(|c| c == '🍎');
    println!("{:?} {:?} {:?}", pieces.next_back(), pieces.next(), pieces.next_back());
    println!("{:?} {:?} {:?}", pieces.next(), pieces.next_back(), pieces.next_back());
    let mut visited = String::new();
    let parts = "x🍰ü,,か".split(|c| {
        visited.push(c);
        c == ',' || c == '🍰'
    }).filter(|part| !part.is_empty()).rev().collect::<Vec<_>>();
    println!("{:?} {}", parts, visited);
    println!("{:?}", "".split(|c| c == ',').next_back());
}
