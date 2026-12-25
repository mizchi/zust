enum Type { Ref(Box<Type>), Scalar }
struct Owner { ty: Type }

fn depth(owner: Option<&Owner>) -> usize {
    let (mut n, mut t) = (0usize, owner.map(|o| &o.ty));
    while let Some(Type::Ref(inner)) = t {
        n += 1;
        t = Some(inner);
    }
    n
}

fn main() {
    let owner = Owner { ty: Type::Ref(Box::new(Type::Ref(Box::new(Type::Scalar)))) };
    println!("{} {}", depth(Some(&owner)), depth(None));
    let first = 10u32;
    let second = Box::new(20u32);
    let mut item = Ok(&first);
    println!("{}", item.unwrap_or(&0));
    item = Ok(&second);
    println!("{}", item.unwrap_or(&0));
    item = Err("end");
    println!("{}", item.unwrap_err());
}
