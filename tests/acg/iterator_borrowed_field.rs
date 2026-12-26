struct Field {
    ty: String,
}
struct State<'a> {
    source: &'a [Field],
}
struct Data<'a> {
    fields: Vec<&'a Field>,
    types: Vec<&'a String>,
}
impl<'a> State<'a> {
    fn fields(&self) -> Vec<&'a Field> {
        self.source.iter().collect()
    }
    fn data(&self) -> Data<'a> {
        let fields = self.fields();
        let types: Vec<_> = fields.iter().map(|f| &f.ty).collect();
        Data { fields, types }
    }
}
fn main() {
    let source = [Field { ty: "A".into() }, Field { ty: "B".into() }];
    let data = State { source: &source }.data();
    println!("{} {}", data.fields.len(), data.types[1]);
}
