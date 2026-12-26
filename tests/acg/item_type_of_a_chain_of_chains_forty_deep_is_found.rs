// A `Chain` of `Chain`s forty deep, as exr's `optional_attributes!` writes: each one's `Item` is its first half's,
// deeper than the bound of nested lookups was
use std::iter::{empty, once};

pub struct Fields(Vec<Option<u32>>);

impl Fields {
    pub fn all(&self) -> impl '_ + Iterator<Item = (&str, u32)> {
        fn named<'t>(name: &'t str, value: &'t Option<u32>) -> impl Iterator<Item = (&'t str, u32)> {
            value.as_ref().map(move |value| (name, *value)).into_iter()
        }
        const fn expect_is_iter<'s, T: Iterator<Item = (&'s str, u32)>>(val: T) -> T {
            val
        }
        macro_rules! iter_all {
            ( $( $value:expr ),* ) => { empty() $( .chain( $value ) )* };
        }
        let named = expect_is_iter(iter_all!(
            named("k0", &self.0[0]), named("k1", &self.0[1]), named("k2", &self.0[2]), named("k3", &self.0[3]),
            named("k4", &self.0[4]), named("k5", &self.0[5]), named("k6", &self.0[6]), named("k7", &self.0[7]),
            named("k8", &self.0[8]), named("k9", &self.0[9]), named("k10", &self.0[10]), named("k11", &self.0[11]),
            named("k12", &self.0[12]), named("k13", &self.0[13]), named("k14", &self.0[14]), named("k15", &self.0[15]),
            named("k16", &self.0[16]), named("k17", &self.0[17]), named("k18", &self.0[18]), named("k19", &self.0[19]),
            named("k20", &self.0[20]), named("k21", &self.0[21]), named("k22", &self.0[22]), named("k23", &self.0[23]),
            named("k24", &self.0[24]), named("k25", &self.0[25]), named("k26", &self.0[26]), named("k27", &self.0[27]),
            named("k28", &self.0[28]), named("k29", &self.0[29]), named("k30", &self.0[30]), named("k31", &self.0[31]),
            named("k32", &self.0[32]), named("k33", &self.0[33]), named("k34", &self.0[34]), named("k35", &self.0[35]),
            named("k36", &self.0[36]), named("k37", &self.0[37]), named("k38", &self.0[38]), named("k39", &self.0[39])
        ));
        named.chain(once(("last", 100)))
    }
}

fn main() {
    let fields = Fields((0..40).map(|i| (i % 3 != 0).then_some(i)).collect());
    let all: Vec<(&str, u32)> = fields.all().collect();
    println!("{} {:?} {:?}", all.len(), all[..3].to_vec(), all.last());
    println!("{}", fields.all().map(|(_, value)| value).sum::<u32>());
}
