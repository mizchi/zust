// `read` and `write` a `use std::fs::..` brings in are fs's, not ptr's (E0133), in the scope of the `use`: a local, a
// field, a method and a macro of the name stay what they are.
use std::fmt::{self, Write as _};
use std::fs::{metadata, read, write};
use std::path::{Path, PathBuf};

mod in_a_block {
    // psm's build script
    pub fn size(path: &str) -> (usize, u64) {
        if !path.is_empty() {
            use std::fs::{metadata, read};
            let data = read(path).expect("read");
            let info = metadata(path).expect("metadata");
            return (data.len(), info.len());
        }
        (0, 0)
    }

    pub fn pointer(x: &mut u8) -> u8 {
        use std::ptr::{read, write};
        unsafe {
            write(x, read(x) + 1);
            read(x)
        }
    }
}

mod reexport {
    pub use std::fs::{read, write};
}

mod own {
    pub mod fs {
        pub fn read(x: u8) -> u8 { x + 1 }
        pub fn write(x: u8) -> u8 { x + 2 }
    }
    use fs::{read, write};
    pub fn both() -> (u8, u8) { (read(1), write(1)) }
}

struct Name(u8);
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "name{}", self.0)
    }
}

#[derive(Debug)]
struct Counts { read: Option<usize>, write: usize }

fn larger(c: Counts) -> usize {
    match c {
        Counts { read: Some(read), write } if read > write => read,
        Counts { read: None, write } => {
            let write = write + 100;
            write
        }
        Counts { write, .. } => write,
    }
}

fn load(path: &Path) -> std::io::Result<Vec<u8>> {
    let data = read(path)?;
    Ok(data)
}

fn main() {
    let path: PathBuf = std::env::temp_dir().join(format!("zust_fs_read_write_{}", std::process::id()));
    let text = path.to_str().unwrap();
    let mut s = String::new();
    write!(s, "{}", Name(7)).unwrap();
    write(&path, &s).unwrap();
    println!("{:?} {}", load(&path).unwrap(), metadata(&path).unwrap().len());
    println!("{:?} {}", in_a_block::size(text), in_a_block::pointer(&mut 4));
    println!("{:?} {}", own::both(), own::fs::read(8));

    reexport::write(&path, [1u8, 2, 3]).unwrap();
    println!("{:?}", reexport::read(&path).unwrap());
    println!("{:?}", [text, "/no_such_file_of_zust"].iter().map(read).map(|r| r.is_ok()).collect::<Vec<_>>());

    // locals of the names, and the fns after their scopes
    let missing = "/no_such_file_of_zust";
    if let Ok(read) = read(&path) {
        println!("{}", read.len());
    }
    while let Some(read) = None::<u8> {
        println!("{}", read);
    }
    for read in 0..2 {
        print!("{} ", read);
    }
    println!("{}", read(missing).is_err());
    match read(missing) {
        Ok(read) => println!("{}", read.len()),
        Err(_) => println!("{:?}", read(&path).map(|write| write.len()).ok()),
    }
    {
        let (read, write) = (3, 4);
        let counts = Counts { read: Some(read), write };
        println!("{counts:?} {}", read + write);
        println!("{} {}", larger(counts), larger(Counts { read: None, write }));
        let Some(read) = Some(|x: u8| x * 2) else { return };
        println!("{}", read(21));
    }
    let read = read(&path).unwrap();
    println!("{}", read.len());
    std::fs::remove_file(&path).unwrap();
}
