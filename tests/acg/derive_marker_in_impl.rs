trait Field<Marker, const OFFSET: usize> {
    fn value() -> u8;
}

struct Outside;

const _: () = { enum LocalMarker {} const _: () = { impl Field<LocalMarker, {0}> for Outside { fn value() -> u8 { 13 } } }; const _: () = { impl Outside { fn get() -> u8 { <Self as Field<LocalMarker, 0>>::value() } } }; };

fn main() {
    println!("{}", Outside::get());
}
