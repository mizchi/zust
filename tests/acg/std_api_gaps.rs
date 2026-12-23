// std APIs a crate survey found missing: char::encode_utf16, [u8]::escape_ascii, env::join_paths, env::home_dir,
// Debug for Command, Metadata::created
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn main() {
    // char::encode_utf16
    let mut buf = [0u16; 2];
    println!("{:?}", 'a'.encode_utf16(&mut buf));
    println!("{:?}", '😀'.encode_utf16(&mut buf));
    let n = 'é'.encode_utf16(&mut buf).len();
    println!("{n} {:?} {:?}", buf, "a😀".encode_utf16().collect::<Vec<u16>>());
    let units = '𝄞'.encode_utf16(&mut buf);
    units[0] = 0;
    println!("{:?}", buf);

    // u8::escape_ascii and [u8]::escape_ascii
    println!("{} {} {}", b'a'.escape_ascii(), b'\n'.escape_ascii(), 0x9du8.escape_ascii());
    println!("{}", b"hi\x00\"\\\t".escape_ascii());
    let bytes: Vec<u8> = b"a\n\x9d".escape_ascii().collect();
    println!("{:?} {}", bytes, String::from_utf8(bytes.clone()).unwrap());
    let v = vec![b'x', 0xff, b'\''];
    println!("{} {:?}", v.escape_ascii(), v[..1].escape_ascii());
    let it = b"q\r".escape_ascii();
    println!("{} {}", it.clone().count(), it);
    println!("{}", b"".escape_ascii().to_string().is_empty());

    // env::join_paths
    let joined = std::env::join_paths(["/a", "/b/c"]).unwrap();
    println!("{:?}", joined);
    println!("{:?}", std::env::join_paths(Vec::<String>::new()).unwrap());
    println!("{:?}", std::env::join_paths(vec![std::path::PathBuf::from("/p"), std::path::PathBuf::from("q")]));
    let split: Vec<_> = std::env::split_paths(&joined).collect();
    println!("{:?}", split);
    let e = std::env::join_paths(["x:y"]).unwrap_err();
    println!("{} | {:?}", e, e);
    let boxed: Box<dyn std::error::Error> = Box::new(std::env::join_paths(["a", "b:c"]).unwrap_err());
    println!("{boxed}");

    // env::home_dir
    unsafe {
        std::env::set_var("HOME", "/home/someone");
    }
    #[allow(deprecated)]
    let home = std::env::home_dir();
    println!("{:?}", home);

    // Debug for Command
    let mut c = Command::new("ls");
    c.arg("-l").arg("a b");
    println!("{:?}", c);
    println!("{:#?}", c);
    let r = &mut c;
    println!("{:?}", r);
    c.env("PATH", "/x").env("B", "1").env_remove("A").current_dir("/tmp");
    println!("{:?}", c);
    println!("{:#?}", c);
    let mut d = Command::new("sh");
    d.env_clear().env("Z", "q\"x").env_remove("Y").arg0("mysh").arg("-c");
    println!("{:?}", d);
    println!("{:#?}", d);
    let mut g = Command::new("q");
    g.env_remove("B").env_remove("A").env("C", "").arg("");
    println!("{:?}", g);
    let mut u = Command::new("p");
    u.gid(3).process_group(0).uid(1);
    println!("{:?}", u);
    println!("{:#?}", u);

    // Metadata::created: the birth time where the filesystem keeps one, else Unsupported
    let dir = std::env::temp_dir().join(format!("zust_created_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("f.txt");
    std::fs::write(&path, b"x").unwrap();
    let now = SystemTime::now();
    let near = |t: SystemTime| {
        let d = if t > now { t.duration_since(now).unwrap() } else { now.duration_since(t).unwrap() };
        d < Duration::from_secs(600) && t > UNIX_EPOCH
    };
    let fine = |r: std::io::Result<SystemTime>| match r {
        Ok(t) => near(t),
        Err(e) => e.kind() == ErrorKind::Unsupported,
    };
    println!("{}", fine(std::fs::metadata(&path).unwrap().created()));
    println!("{}", fine(std::fs::symlink_metadata(&path).unwrap().created()));
    println!("{}", fine(std::fs::File::open(&path).unwrap().metadata().unwrap().created()));
    for entry in std::fs::read_dir(&dir).unwrap() {
        println!("{}", fine(entry.unwrap().metadata().unwrap().created()));
    }
    match std::fs::metadata("/proc/self/stat").unwrap().created() {
        Ok(_) => println!("procfs has a birth time"),
        Err(e) => println!("{:?} {} | {:?}", e.kind(), e, e),
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
