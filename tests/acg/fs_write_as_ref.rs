// `fs::write` takes any `C: AsRef<[u8]>`, a type of the program's too (tokio's `OwnedBuf` of `tokio::fs::write`)
struct Buf {
    data: Vec<u8>,
    pos: usize,
}
impl AsRef<[u8]> for Buf {
    fn as_ref(&self) -> &[u8] {
        &self.data[self.pos..]
    }
}
fn main() {
    let dir = std::env::temp_dir().join(format!("zust_fs_write_as_ref_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.txt");
    std::fs::write(&p, Buf { data: b"xxhello".to_vec(), pos: 2 }).unwrap();
    println!("{}", std::fs::read_to_string(&p).unwrap());
    std::fs::write(&p, "str").unwrap();
    std::fs::write(&p, String::from("string") + "!").unwrap();
    println!("{}", std::fs::read_to_string(&p).unwrap());
    std::fs::write(&p, vec![b'v', b'e', b'c']).unwrap();
    std::fs::write(&p, [b'a'; 3]).unwrap();
    println!("{:?}", std::fs::read(&p).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}
