// A closure that gives away a capture whose type has a Drop impl (`.map(|a| (stream, a))`, mio's accept): called by
// value, it runs the entry that owns its environment, where the capture is a local with its drop flag.
struct Fd(i32);
impl Drop for Fd {
    fn drop(&mut self) {
        println!("drop Fd({})", self.0);
    }
}
fn addr(ok: bool) -> Result<u16, String> {
    if ok { Ok(80) } else { Err("no".to_string()) }
}
fn accept(ok: bool) -> Result<(Fd, u16), String> {
    let stream = Fd(3);
    addr(ok).map(|a| (stream, a))
}
fn pick(o: Option<u8>) -> Option<(Fd, Fd, u8)> {
    let a = Fd(10);
    let b = Fd(11);
    o.map(|n| {
        println!("in closure");
        (b, a, n)
    })
}
fn main() {
    match accept(true) {
        Ok((s, a)) => println!("ok {} {}", s.0, a),
        Err(e) => println!("err {e}"),
    }
    println!("--");
    match accept(false) {
        Ok((s, a)) => println!("ok {} {}", s.0, a),
        Err(e) => println!("err {e}"),
    }
    println!("--");
    let r = pick(Some(1));
    println!("picked {}", r.is_some());
    drop(r);
    println!("--");
    let r = pick(None);
    println!("picked {}", r.is_some());
    // an FnOnce called directly, and one never called
    let f = Fd(20);
    let g = move || f;
    let back = g();
    println!("back {}", back.0);
    let f = Fd(21);
    let g = move || f;
    drop(g);
    println!("end");
}
