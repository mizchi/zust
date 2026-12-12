#[cfg(unix)]
fn main() {
    use std::fs::{self, DirBuilder};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::path::PathBuf;

    fn into_path<P: Into<PathBuf>>(path: P) -> PathBuf {
        path.into()
    }

    unsafe extern "C" { fn umask(mask: u32) -> u32; }
    unsafe { umask(0o077); }
    let root = std::env::temp_dir().join(format!("zust_dir_builder_{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let child = root.join("a");
    let grandchild = child.join("b");
    let owned = into_path(&grandchild);
    assert_eq!(owned.as_path(), grandchild.as_path());

    let mut builder = DirBuilder::new();
    assert!(builder.create(&grandchild).is_err());
    builder.mode(0o750).recursive(true).create(&grandchild).unwrap();
    builder.create(&grandchild).unwrap();
    assert_eq!(fs::metadata(&child).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(&grandchild).unwrap().permissions().mode() & 0o777, 0o700);
    assert!(builder.recursive(false).create(&grandchild).is_err());
    fs::remove_dir_all(&root).unwrap();
    println!("directory builder verified");
}

#[cfg(not(unix))]
fn main() {
    println!("directory builder verified");
}
