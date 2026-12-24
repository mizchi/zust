// `(*self).into()` in a body bounded by `T: Into<ItemId>`, instantiated with T = ItemId itself: std's
// `impl<T> From<T> for T`, not the source of another `From<_> for ItemId` impl
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct ItemId(usize);
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TypeId(ItemId);
impl From<TypeId> for ItemId {
    fn from(id: TypeId) -> ItemId {
        id.0
    }
}

struct Ctx {
    items: Vec<String>,
}

impl Ctx {
    fn resolve<Id: Into<ItemId>>(&self, id: Id) -> &String {
        let i: ItemId = id.into();
        &self.items[i.0]
    }
}

trait Describe {
    fn describe(&self, ctx: &Ctx) -> String;
}

impl<T> Describe for T
where
    T: Copy + Into<ItemId>,
{
    fn describe(&self, ctx: &Ctx) -> String {
        ctx.resolve((*self).into()).to_uppercase()
    }
}

fn index_of<T: Copy + Into<ItemId>>(t: &T) -> usize {
    let id: ItemId = Ctx::id((*t).into());
    id.0
}

impl Ctx {
    fn id<Id: Into<ItemId>>(id: Id) -> ItemId {
        id.into()
    }
}

fn main() {
    let ctx = Ctx { items: vec!["zero".into(), "one".into(), "two".into()] };
    println!("{} {}", TypeId(ItemId(1)).describe(&ctx), ItemId(2).describe(&ctx));
    println!("{} {}", index_of(&TypeId(ItemId(1))), index_of(&ItemId(0)));
}
