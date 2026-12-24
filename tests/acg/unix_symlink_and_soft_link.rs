use std::path::Path;

fn main() {
    let dir = std::env::temp_dir().join(format!("zust_symlink_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("target.txt");
    std::fs::write(&target, "hi").unwrap();
    let link = dir.join("link.txt");
    std::os::unix::fs::symlink(Path::new(&target), &link).unwrap();
    println!("{}", std::fs::read_to_string(&link).unwrap());
    println!("{}", std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    let again = std::os::unix::fs::symlink(&target, &link);
    println!("{:?}", again.map_err(|e| e.kind()));
    // (fs::soft_link alone, without hard_link: its extern is selected by its own name)
    let soft = dir.join("soft.txt");
    #[allow(deprecated)]
    let r = std::fs::soft_link(&target, &soft);
    println!("{} {}", r.is_ok(), std::fs::read_to_string(&soft).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}
