// (bindgen's `Builder::command_line_flags`: the last input header first, through `split_last` of the Vec itself, whose
// `header.clone()` is a `Box<str>` made a String by `into`)
struct Options {
    input_headers: Vec<Box<str>>,
}

fn flags(o: &Options) -> Vec<String> {
    let mut args = vec![];
    let headers = match o.input_headers.split_last() {
        Some((header, headers)) => {
            args.push(header.clone().into());
            headers
        }
        None => &[],
    };
    for header in headers {
        args.push("-include".to_owned());
        args.push(header.clone().into());
    }
    args
}

fn main() {
    let o = Options { input_headers: vec!["a.h".into(), "b.h".into(), "c.h".into()] };
    println!("{:?}", flags(&o));
    let v: Vec<Box<str>> = vec!["x".into(), "y".into()];
    let (first, rest) = v.split_first().unwrap();
    let s: String = first.clone().into();
    let names: Vec<Box<[u8]>> = vec![vec![1u8, 2].into_boxed_slice(), vec![3u8].into_boxed_slice()];
    let (last, _) = names.split_last().unwrap();
    let bytes: Vec<u8> = last.clone().into();
    println!("{} {} {:?}", s, rest.len(), bytes);
    let e: Vec<Box<str>> = vec![];
    println!("{:?} {:?}", e.split_first().is_none(), flags(&Options { input_headers: e.clone() }));
}
