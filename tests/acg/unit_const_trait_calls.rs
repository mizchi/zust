trait Factor<Unit, Number> {
    const VALUE: Number;
}

#[derive(Clone, Copy)]
struct Source;
struct Base;
struct Other;

impl Factor<Base, i32> for Source {
    const VALUE: i32 = 60;
}

impl Factor<Other, i32> for Source {
    const VALUE: i32 = 8;
}

impl Factor<Base, i8> for Source {
    const VALUE: i8 = 9;
}

const fn factor<Unit, Number, Larger: Factor<Unit, Number> + Copy>(_: Larger) -> Number {
    Larger::VALUE
}

impl Base {
    const fn per<Number>(source: impl Factor<Self, Number> + Copy) -> Number {
        factor(source)
    }
}

struct Data<const N: i32>;
type Bucket = Data<{ Base::per::<i32>(Source) }>;

type SignedBucket = Data<{ Base::per::<i8>(Source) as i32 }>;
struct Container(Bucket, SignedBucket);

fn main() {
    let _: Container = Container(Data::<60>, Data::<9>);
}
