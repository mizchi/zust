struct State<'a> {
    input: &'a [u8],
    name: String,
    children: Vec<State<'a>>,
}

fn child(input: &[u8], name: String, n: u8) -> Result<State<'_>, ()> {
    if n == 0 {
        return Err(());
    }
    Ok(State { input, name, children: Vec::new() })
}

fn parent(input: &[u8], name: String, enabled: bool) -> Result<State<'_>, ()> {
    let children: Result<Vec<_>, ()> = if enabled {
        input.iter().copied().map(|n| child(input, name.clone(), n)).collect()
    } else {
        Ok(vec![])
    };
    Ok(State { input, name, children: children? })
}

fn main() {
    let s = parent(&[7, 11], "label".to_string(), true).unwrap();
    println!("{} {} {}", s.input[0], s.name, s.children.len());
}
