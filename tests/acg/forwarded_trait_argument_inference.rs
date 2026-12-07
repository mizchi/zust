struct Item;
struct Shared;
struct Exclusive;
struct Mutation;
struct Read;
struct Direct([u8; 5]);
struct Primary([u8; 7]);
struct Secondary([u8; 11]);

trait PrimaryAccess {}
trait SecondaryAccess {}
impl PrimaryAccess for Item {}
impl SecondaryAccess for Item {}

trait Certify<Mode, Reason> {}
impl Certify<Shared, Direct> for Item {}
impl<T: PrimaryAccess> Certify<Exclusive, Primary> for T {}
impl<T: SecondaryAccess> Certify<Exclusive, Secondary> for T {}

trait Compatible<Mode, Reason> {}
impl<T, Mode, R> Compatible<Mode, (Read, R)> for T where T: Certify<Mode, R> {}

trait Change<Mode, Reason> {}
impl<T, Mode, R> Change<Mode, (Mutation, R)> for T where T: Compatible<Mode, R> {}

trait ChangeFrom<Mode, Reason> {}
impl<T, Mode, R> ChangeFrom<Mode, R> for T where T: Change<Mode, R> {}

fn from_arguments<T, Mode, R>(_: T, _: Mode) -> usize
where
    T: ChangeFrom<Mode, R>,
{
    core::mem::size_of::<R>()
}

struct Wrap<T>(T);

impl<T> Wrap<T> {
    fn size<R>(self) -> usize where T: ChangeFrom<Exclusive, R> {
        core::mem::size_of::<R>()
    }
}

fn from_declared_bound<T: PrimaryAccess>(value: Wrap<T>) -> usize {
    value.size::<(_, (_, _))>()
}

fn main() {
    let direct = from_arguments::<_, _, (_, (_, _))>(Item, Shared);
    let declared = from_declared_bound(Wrap(Item));
    println!("{direct} {declared}");
}
