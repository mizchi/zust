// `&self` methods whose results are an ADT of the referent's lifetime through a `Result<T>` alias, called on a
// local reference and in `opt.as_ref().map(|t| t.descriptors())`: none holds the reference's loan (object's pe/import.rs)
#[derive(Debug)]
pub struct Error(&'static str);
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, Copy)]
pub struct Bytes<'data>(&'data [u8]);
pub struct Table<'data> { data: Bytes<'data>, addr: u32 }
#[derive(Debug)]
pub struct Descs<'data> { data: Bytes<'data> }
impl<'data> Table<'data> {
    pub fn descriptors(&self) -> Result<Descs<'data>> { Ok(Descs { data: self.data }) }
    pub fn name(&self, a: u32) -> Result<&'data [u8]> { Ok(&self.data.0[a as usize..]) }
}
fn import_table<'data>(d: &'data [u8]) -> Result<Option<Table<'data>>> { Ok(Some(Table { data: Bytes(d), addr: 0 })) }
pub struct It<'data> { table: Option<Table<'data>>, descs: Option<Descs<'data>>, library: &'data [u8] }
impl<'data> It<'data> {
    fn new(d: &'data [u8]) -> Result<Self> {
        let table = import_table(d)?;
        let descs = table.as_ref().map(|table| table.descriptors()).transpose()?;
        Ok(It { table, descs, library: &[] })
    }
    fn next(&mut self) -> Result<Option<&'data [u8]>> {
        while let Some(table) = self.table.as_ref() {
            if self.descs.is_some() {
                self.library = table.name(1)?;
                self.descs = None;
                continue;
            }
            self.table = None;
        }
        Ok(Some(self.library))
    }
}
fn main() { let d = [1u8, 2, 3]; let mut i = It::new(&d).unwrap(); println!("{:?} {}", i.next(), i.table.map(|t| t.addr).unwrap_or(9)); }
