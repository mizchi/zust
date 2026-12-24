// An alias that fixes a struct's lifetimes to 'static, written in a signature without lifetimes: the result is the
// struct at 'static, not at the region `&self` elides (zip's `fn options(&self) -> SimpleFileOptions`, with `type
// SimpleFileOptions = FileOptions<'static, 'static, ()>`, built on into a `FullFileOptions<'static, 'static>`)
use std::sync::Arc;

#[derive(Default)]
pub struct Ext {
    fields: Arc<Vec<u8>>,
    comment: Option<Box<str>>,
}

pub struct Opts<'k, 'n, T> {
    key: Option<&'k str>,
    name: Option<&'n str>,
    ext: T,
}

pub type Simple = Opts<'static, 'static, ()>;
pub type Full<'k, 'n> = Opts<'k, 'n, Ext>;

impl Ext {
    pub fn add<D: AsRef<[u8]>>(&mut self, id: u16, data: D) -> Result<(), String> {
        Arc::make_mut(&mut self.fields).extend_from_slice(data.as_ref());
        Arc::make_mut(&mut self.fields).push(id as u8);
        Ok(())
    }
}

impl Opts<'_, '_, Ext> {
    pub fn with_comment<S: Into<Box<str>>>(mut self, c: S) -> Self {
        self.ext.comment = Some(c.into());
        self
    }
    pub fn add<D: AsRef<[u8]>>(&mut self, id: u16, data: D) -> Result<(), String> {
        self.ext.add(id, data)
    }
    pub fn with_stamp(mut self, m: Option<u32>) -> Result<Self, String> {
        self.ext.add(9, [m.unwrap_or(0) as u8])?;
        Ok(self)
    }
}

impl<'k, 'n> Opts<'k, 'n, ()> {
    pub fn into_full(self) -> Full<'k, 'n> {
        Opts { key: self.key, name: self.name, ext: Ext::default() }
    }
}

struct File {
    comment: String,
    extras: Vec<Vec<u8>>,
}

impl File {
    fn options(&self) -> Simple {
        Opts { key: None, name: Some("n"), ext: () }
    }
    fn comment(&self) -> &str {
        &self.comment
    }
}

fn build(file: &File, stamp: bool) -> Result<Full<'static, 'static>, String> {
    let mut options = file.options().into_full();
    if !file.comment().is_empty() {
        options = options.with_comment(file.comment());
    }
    for (i, extra) in file.extras.iter().enumerate() {
        if stamp && i == 0 {
            options = options.with_stamp(Some(3))?;
            continue;
        }
        let buff = extra.clone();
        if buff.len() >= 4 {
            let id = u16::from_le_bytes([buff[0], buff[1]]);
            options.add(id, &buff[4..])?;
        }
    }
    Ok(options)
}

fn simple(file: &File) -> Opts<'static, 'static, ()> {
    file.options()
}

fn main() {
    let f = File { comment: "c".into(), extras: vec![vec![1, 0, 0, 0, 5], vec![2, 0, 0, 0, 6, 7]] };
    let o = build(&f, false).unwrap();
    println!("{:?} {:?} {:?} {:?}", o.key, o.name, o.ext.fields, o.ext.comment);
    let o = build(&f, true).unwrap();
    println!("{:?}", o.ext.fields);
    println!("{:?}", simple(&f).name);
}
