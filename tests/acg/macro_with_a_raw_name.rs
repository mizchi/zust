// A macro defined by its raw name, `macro_rules! r#try_recurse` (cpp_demangle), is called by either spelling
macro_rules! r#try_recurse {
    ($expr:expr $(,)?) => {
        match $expr {
            Err(e) => return Err(e),
            val => val,
        }
    };
}

fn half(x: u32) -> Result<u32, String> {
    if x % 2 == 0 { Ok(x / 2) } else { Err(format!("odd {x}")) }
}

fn quarter(x: u32) -> Result<u32, String> {
    let h = try_recurse!(half(x))?;
    let q = r#try_recurse!(half(h),)?;
    Ok(q)
}

fn main() {
    println!("{:?} {:?} {:?}", quarter(8), quarter(6), quarter(5));
}
