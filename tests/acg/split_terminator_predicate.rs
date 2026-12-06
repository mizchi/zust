use std::path;

fn main() {
    let paths: Vec<&str> = "/a//b/".split_terminator(path::is_separator).collect();
    println!("{:?}", paths);
    let empty = "".split_terminator(path::is_separator).next();
    println!("{:?}", empty);
    let separator = 'é';
    let letters: Vec<&str> = "éαéβé".split_terminator(|ch| ch == separator).collect();
    println!("{:?}", letters);
}
