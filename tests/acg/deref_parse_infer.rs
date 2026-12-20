struct Parts {
    scheme: Option<u16>,
}
struct BytesStr(String);
impl std::ops::Deref for BytesStr {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
fn read(s: Option<BytesStr>) -> Result<u16, ()> {
    let mut parts = Parts { scheme: None };
    if let Some(scheme) = s {
        let maybe_scheme = scheme.parse();
        let scheme = maybe_scheme.or_else(|_| {
            return Err(());
        })?;
        if parts.scheme.is_none() {
            parts.scheme = Some(scheme);
        }
    }
    Ok(parts.scheme.unwrap())
}
fn main() {
    println!("{:?}", read(Some(BytesStr(String::from("33")))));
}
