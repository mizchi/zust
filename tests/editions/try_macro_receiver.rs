// `try!(e)` (2015) is `e?`: its value is the Ok's, as a method's receiver and a `for` loop's iterable
#[derive(Debug)]
enum Error {
    A(String),
}

fn stem(path: &str) -> Result<usize, Error> {
    let s = try!(path.rsplit('/').next().ok_or_else(|| Error::A(String::from("bogus")))).to_uppercase();
    Ok(s.len())
}

fn count(v: Vec<Result<u8, String>>) -> Result<u32, Error> {
    let mut k = 0;
    for x in try!(Ok::<_, Error>(v)) {
        k += try!(x.map_err(Error::A)) as u32;
    }
    Ok(k)
}

fn main() {
    println!("{:?}", stem("/a/b.pc"));
    println!("{:?}", count(vec![Ok(1), Ok(2)]));
    println!("{:?}", count(vec![Ok(1), Err(String::from("e"))]));
}
