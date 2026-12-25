struct Cloner(u32);

impl Cloner {
    fn type_id(&mut self, id: &mut u32) {
        *id += self.0;
    }
}

fn imported() {
    use std::any::{Any, TypeId};
    let c = Cloner(3);
    println!("{}", c.type_id() == TypeId::of::<Cloner>());
}

fn main() {
    let mut c = Cloner(5);
    let mut id = 1u32;
    c.type_id(&mut id);
    println!("{}", id);
    imported();
}
