use std::fs::{self, File};
use std::os::unix::fs::{DirEntryExt, MetadataExt, PermissionsExt};
use std::io;
fn main() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("zust_gap_{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let p = dir.join("f.txt");
    let f = File::create(&p)?;
    f.set_permissions(fs::Permissions::from_mode(0o640))?;
    println!("{:o}", f.metadata()?.permissions().mode() & 0o777);
    let mut perm = f.metadata()?.permissions();
    perm.set_readonly(true);
    f.set_permissions(perm)?;
    println!("{:o}", fs::metadata(&p)?.permissions().mode() & 0o777);
    for e in fs::read_dir(&dir)? {
        let e = e?;
        println!("{:?} {}", e.file_name(), e.ino() == e.metadata()?.ino() && e.ino() != 0);
    }
    fs::remove_dir_all(&dir)?;
    let e = io::Error::new(io::ErrorKind::Other, "inner message");
    match e.get_ref() {
        Some(inner) => println!("some {inner} {inner:?} {}", inner.source().is_none()),
        None => println!("none"),
    }
    let e = io::Error::from_raw_os_error(2);
    println!("{}", e.get_ref().is_none());
    let e = io::Error::from(io::ErrorKind::NotFound);
    println!("{}", e.get_ref().is_none());
    Ok(())
}
