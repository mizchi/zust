#[derive(Debug, Copy, Clone, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(usize);

#[derive(Debug, Copy, Clone, Eq, PartialOrd, Ord, Hash)]
pub struct TypeId(ItemId);

impl From<TypeId> for ItemId {
    fn from(id: TypeId) -> ItemId {
        id.0
    }
}

impl<T> ::std::cmp::PartialEq<T> for ItemId
where
    T: Copy + Into<ItemId>,
{
    fn eq(&self, rhs: &T) -> bool {
        let rhs: ItemId = (*rhs).into();
        self.0 == rhs.0
    }
}

impl<T> ::std::cmp::PartialEq<T> for TypeId
where
    T: Copy + Into<ItemId>,
{
    fn eq(&self, rhs: &T) -> bool {
        let rhs: ItemId = (*rhs).into();
        self.0 == rhs
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartialType {
    decl: u32,
    id: ItemId,
}

fn main() {
    let a = PartialType { decl: 1, id: ItemId(3) };
    let b = PartialType { decl: 1, id: ItemId(3) };
    let c = PartialType { decl: 1, id: ItemId(4) };
    println!("{} {} {} {}", a == b, a == c, ItemId(5) == TypeId(ItemId(5)), TypeId(ItemId(2)) == ItemId(3));
}
