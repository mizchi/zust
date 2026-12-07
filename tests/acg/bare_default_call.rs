fn default() -> usize {
    7
}

fn select(count: i32) -> usize {
    let default = || (1..=3).last().unwrap_or(1);
    match count {
        n @ 1.. => return n as usize,
        0 => return default(),
        _ => {}
    }
    default()
}

fn main() {
    println!("{} {} {} {}", default(), select(0), select(-1), usize::default());
}
