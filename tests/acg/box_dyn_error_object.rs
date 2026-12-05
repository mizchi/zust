// `Box<dyn Error>` is a trait object, as std's: `?` / `.into()` / `From::from` / `Box::from` box the error (a `&str` or
// `String` as std's text error), and `is` / `downcast_ref` / `downcast_mut` / `downcast` / `source()` see the error itself
use std::error::Error;
use std::fmt;

#[derive(Debug)]
struct MyErr {
    code: i32,
}
impl fmt::Display for MyErr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "my error {}", self.code)
    }
}
impl Error for MyErr {}

#[derive(Debug)]
struct Wrap {
    inner: MyErr,
}
impl fmt::Display for Wrap {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "wrapped")
    }
}
impl Error for Wrap {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.inner)
    }
}

fn fails(n: i32) -> Result<i32, MyErr> {
    if n > 2 { Err(MyErr { code: n }) } else { Ok(n) }
}

fn run(n: i32) -> Result<i32, Box<dyn Error>> {
    let v = fails(n)?;
    let p: i32 = "12".parse()?;
    Ok(v + p)
}

fn text() -> Result<(), Box<dyn Error + Send + Sync>> {
    Err("plain text".into())
}

fn source_text(e: &dyn Error) -> String {
    e.source().map(|s| s.to_string()).unwrap_or_default()
}

fn main() {
    println!("{:?}", run(1));
    let e = run(5).unwrap_err();
    println!("{} / {:?} / {}", e, e, e.to_string());
    println!("is MyErr: {} is Wrap: {}", e.is::<MyErr>(), e.is::<Wrap>());
    if let Some(m) = e.downcast_ref::<MyErr>() {
        println!("code {}", m.code);
    }
    println!("{:?}", run(7).map_err(|e| e.to_string()));

    let b: Box<dyn Error> = Box::new(Wrap { inner: MyErr { code: 7 } });
    println!("{} -> {}", b, source_text(&*b));

    let t = text().unwrap_err();
    println!("{} {:?} {}", t, t, t.is::<MyErr>());
    let s: Box<dyn Error> = String::from("owned").into();
    let f: Box<dyn Error + Send + Sync> = From::from("from");
    let g = Box::<dyn Error>::from(format!("x{}", 1));
    let h: Box<dyn Error> = MyErr { code: 2 }.into();
    println!("{} {:?} | {} | {} | {}", s, s, f, g, h);

    let mut m: Box<dyn Error> = Box::new(MyErr { code: 1 });
    if let Some(inner) = m.downcast_mut::<MyErr>() {
        inner.code = 40;
    }
    println!("{}", m);
    match m.downcast::<MyErr>() {
        Ok(mine) => println!("owned code {}", mine.code),
        Err(_) => println!("not mine"),
    }
    match h.downcast::<Wrap>() {
        Ok(_) => println!("a Wrap"),
        Err(back) => println!("still {}", back),
    }
}
