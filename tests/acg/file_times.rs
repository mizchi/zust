use std::fs::{self, File, FileTimes};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn secs(t: SystemTime) -> (u64, u32) {
    let d = t.duration_since(UNIX_EPOCH).unwrap();
    (d.as_secs(), d.subsec_nanos())
}

fn main() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("zust_file_times_{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let p = dir.join("a.txt");
    fs::write(&p, b"hello")?;
    let f = File::options().write(true).open(&p)?;

    let a = UNIX_EPOCH + Duration::new(1_000_000_000, 123_000_000);
    let m = UNIX_EPOCH + Duration::new(1_500_000_000, 456_000_000);
    println!("{:?}", FileTimes::new());
    let times = FileTimes::new().set_accessed(a).set_modified(m);
    println!("{:?}", times);
    f.set_times(times)?;
    let md = f.metadata()?;
    println!("{:?} {:?}", secs(md.accessed()?), secs(md.modified()?));

    // only one of the two: the other stays
    let m2 = UNIX_EPOCH + Duration::new(1_600_000_000, 0);
    f.set_times(FileTimes::new().set_modified(m2))?;
    let md = fs::metadata(&p)?;
    println!("{:?} {:?}", secs(md.accessed()?), secs(md.modified()?));
    let a2 = UNIX_EPOCH + Duration::new(1_700_000_000, 999_999_999);
    f.set_times(FileTimes::default().set_accessed(a2))?;
    let md = fs::metadata(&p)?;
    println!("{:?} {:?}", secs(md.accessed()?), secs(md.modified()?));

    // set_modified, and a copy of the times
    f.set_modified(UNIX_EPOCH + Duration::new(86_400, 1))?;
    let md = fs::metadata(&p)?;
    println!("{:?} {:?}", secs(md.accessed()?), secs(md.modified()?));
    let t = FileTimes::new().set_modified(m);
    let t2 = t;
    f.set_times(t)?;
    f.set_times(t2.clone())?;
    println!("{:?}", secs(fs::metadata(&p)?.modified()?));

    // nothing set: nothing changes
    f.set_times(FileTimes::new())?;
    let md = fs::metadata(&p)?;
    println!("{:?} {:?}", secs(md.accessed()?), secs(md.modified()?));

    // a file opened for reading only takes them too; a bad descriptor is an error
    let r = File::open(&p)?;
    r.set_times(FileTimes::new().set_modified(m2))?;
    println!("{:?}", secs(fs::metadata(&p)?.modified()?));

    drop(f);
    drop(r);
    fs::remove_dir_all(&dir)?;
    Ok(())
}
