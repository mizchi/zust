#[allow(dead_code)]
enum Either<L, R> {
    Left(L),
    Right(R),
}
struct Item {
    code: String,
}
fn attr(_code: &String, temp: &String) -> Result<Option<String>, ()> {
    Ok(Some(temp.clone()))
}
type View<'a> = (&'a String, Either<u8, &'a Item>, Option<String>);
fn views(entries: &[Item]) -> Result<Vec<View<'_>>, ()> {
    let key = &String::from("A");
    let list = entries
        .iter()
        .map(|entry| {
            if entry.code.is_empty() {
                return Err(());
            }
            let label = attr(&entry.code, key)?;
            Ok((&entry.code, Either::Right(entry), label))
        })
        .collect::<Result<Vec<_>, ()>>()?;
    Ok(list)
}
fn main() {
    let entries = [Item {
        code: String::from("hi"),
    }];
    let a = views(&entries).unwrap();
    println!("{} {:?}", a[0].0, a[0].2);
}
