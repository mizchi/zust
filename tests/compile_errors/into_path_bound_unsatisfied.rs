fn path(p: impl Into<std::path::PathBuf>) -> std::path::PathBuf { p.into() }
fn main() { println!("{:?}", path(3u32)); }
