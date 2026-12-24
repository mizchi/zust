use std::fs::{self, FileTimes};
use std::os::unix::fs::symlink;
use std::time::{Duration, UNIX_EPOCH};

fn main() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("zust_path_times_{}", std::process::id()));
    fs::create_dir(&dir)?;
    let file = dir.join("target");
    let link = dir.join("link");
    fs::write(&file, b"hello")?;
    symlink(&file, &link)?;
    let a = UNIX_EPOCH + Duration::new(1_000_000_000, 123);
    let b = UNIX_EPOCH + Duration::new(1_500_000_000, 456);
    let c = UNIX_EPOCH - Duration::new(1, 789);
    fs::set_times(&file, FileTimes::new().set_accessed(a).set_modified(b))?;
    fs::set_times_nofollow(&link, FileTimes::new().set_modified(a))?;
    assert_eq!(fs::symlink_metadata(&link)?.modified()?, a);
    assert_eq!(fs::metadata(&file)?.modified()?, b);
    fs::set_times(link.as_path(), FileTimes::new().set_modified(c))?;
    fs::set_times(&file, FileTimes::new())?;
    assert_eq!(fs::metadata(&file)?.accessed()?, a);
    assert_eq!(fs::metadata(&file)?.modified()?, c);
    assert_eq!(fs::symlink_metadata(&link)?.modified()?, a);
    assert!(fs::set_times("bad\0path", FileTimes::new().set_modified(b)).is_err());
    fs::remove_file(&file)?;
    assert!(fs::set_times(&link, FileTimes::new().set_modified(b)).is_err());
    fs::set_times_nofollow(&link, FileTimes::new().set_modified(b))?;
    assert_eq!(fs::symlink_metadata(&link)?.modified()?, b);
    fs::remove_dir_all(&dir)?;
    println!("ok");
    Ok(())
}
