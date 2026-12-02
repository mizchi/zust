use std::fs;
use std::os::unix::fs::PermissionsExt;
fn main() {
    let d = std::env::temp_dir().join(format!("zust_fcp_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    let a = d.join("a.sh");
    let b = d.join("b.sh");
    let p = d.join("p.txt");
    let q = d.join("q.txt");
    fs::write(&a, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&a, fs::Permissions::from_mode(0o750)).unwrap();
    fs::write(&p, "secret").unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
    println!("{}", fs::copy(&a, &b).unwrap());
    println!("{}", fs::copy(&p, &q).unwrap());
    println!("{:o} {:o}", fs::metadata(&b).unwrap().permissions().mode() & 0o7777, fs::metadata(&q).unwrap().permissions().mode() & 0o7777);
    fs::set_permissions(&q, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(fs::copy(&p, &q).unwrap(), 6);
    assert_eq!(fs::metadata(&q).unwrap().permissions().mode() & 0o7777, 0o600);
    let bad = format!("{}\0suffix", q.to_str().unwrap());
    assert!(fs::copy(&a, &bad).is_err());
    assert!(fs::copy(&bad, &q).is_err());
    assert_eq!(fs::read_to_string(&q).unwrap(), "secret");
    assert!(fs::copy(&d, d.join("subdir")).is_err());
    println!("{}", fs::copy(d.join("missing"), d.join("x")).is_err());
    fs::remove_dir_all(&d).unwrap();
}
