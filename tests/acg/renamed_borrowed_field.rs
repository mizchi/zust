mod first {
    pub fn types() -> u32 {
        1
    }
}
mod second {
    fn types(items: &[u8]) -> Vec<u8> {
        items.to_vec()
    }
    struct C<'a> {
        types: &'a Vec<u8>,
    }
    pub fn test(items: Vec<u8>) {
        let types = types(&items);
        for _item in items.into_iter() {
            let x = C { types: &types };
            println!("{}", x.types.len());
        }
    }
}
fn main() {
    println!("{}", first::types());
    second::test(vec![1, 2]);
}
