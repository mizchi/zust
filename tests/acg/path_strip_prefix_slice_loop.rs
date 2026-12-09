// `obj.strip_prefix(dir)` of `obj` bound by a for loop over a `&[&Path]`: Path's strip_prefix (a Result), not
// str's (an Option) (cc's `for obj in objs { match obj.strip_prefix(dir) { Ok(..) => .., Err(_) => .. } }`)
use std::path::{Path, PathBuf};
fn f(dst: &Path, objs: &[&Path]) -> Vec<String> {
    let mut out = Vec::new();
    let dir = dst.parent().filter(|d| d.is_absolute());
    if let Some(dir) = dir {
        let cur = PathBuf::from("/x");
        for obj in objs {
            match obj.strip_prefix(dir) {
                Ok(r) => out.push(r.display().to_string()),
                Err(_) if obj.is_relative() => out.push(cur.join(obj).display().to_string()),
                Err(_) => out.push(obj.display().to_string()),
            };
        }
    }
    out
}
fn main() { println!("{:?}", f(Path::new("/a/lib.a"), &[Path::new("/a/b.o"), Path::new("c.o"), Path::new("/z/d.o")])); }
