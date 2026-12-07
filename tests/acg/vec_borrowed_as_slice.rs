fn show(style: u8) {
    let fields: &[_] = &match style {
        0 => {
            if style == 0 { vec![] } else { unreachable!() }
        }
        1 => vec![String::from("field")],
        _ => ["other"].into_iter().map(String::from).collect(),
    };
    println!("{} {:?}", fields.len(), fields.first());
}

fn main() {
    let empty: &[u16] = &vec![];
    println!("{}", empty.len());
    for style in 0..3 {
        show(style);
    }
}
