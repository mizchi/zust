use std::slice;

struct Entry<'data>(&'data u8);
struct Raw<'data>(Vec<Entry<'data>>);
struct Table<'data, 'file>(&'file Raw<'data>);
struct Symbol<'data, 'file>(&'file Entry<'data>);
struct Symbols<'data, 'file>(slice::Iter<'file, Entry<'data>>);

impl<'data, 'file> Iterator for Symbols<'data, 'file> {
    type Item = Symbol<'data, 'file>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(Symbol)
    }
}

trait SymbolTable<'data> {
    type Symbol;
    type Symbols: Iterator<Item = Self::Symbol>;
    fn symbols(&self) -> Self::Symbols;
}

impl<'data, 'file> SymbolTable<'data> for Table<'data, 'file> {
    type Symbol = Symbol<'data, 'file>;
    type Symbols = Symbols<'data, 'file>;
    fn symbols(&self) -> Self::Symbols { Symbols(self.0.0.iter()) }
}

fn main() {
    let byte = 42;
    let raw = Raw(vec![Entry(&byte)]);
    let table = Table(&raw);
    println!("{}", *table.symbols().next().unwrap().0.0);
}
