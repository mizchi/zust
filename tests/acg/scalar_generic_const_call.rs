const fn id<T>(value: T) -> T { value }
const fn pick<T: Copy>(first: T, _: T) -> T { first }
const fn identity_bool<T>(value: T) -> T { let copy = value; copy }
const REFERENCE: &usize = &2;
const CHARACTER: char = 'A';
struct CharacterComparison([u8; (CHARACTER == 'A') as usize]);
struct CharacterCastComparison([u8; ((('A' as char) == 'A') && ((66 as char) == 'B')) as usize]);
struct CharacterBounds([u8; ((char::MAX == '\u{10ffff}') && (char::REPLACEMENT_CHARACTER == '\u{fffd}')) as usize]);
const fn width<T: Copy>(_: T) -> usize {
    let bytes = core::mem::size_of::<T>();
    id::<usize>(bytes + *REFERENCE)
}
struct Signed<const N: i16>;
impl<const N: i16> Signed<N> { fn get(self) -> i16 { N } }
struct Count<const N: usize>;
impl<const N: usize> Count<N> { fn get(self) -> usize { N } }
struct Choice<const FLAG: bool>;
impl<const FLAG: bool> Choice<FLAG> { fn get(self) -> bool { FLAG } }
fn main() {
    let named = Count::<{ id::<usize>(CHARACTER as usize) }>.get();
    let compound = Count::<{ id::<usize>((if true { 'B' } else { 'C' }) as usize) }>.get();
    let selected = Count::<{ id::<usize>(if true { 7 } else { 1usize / 0 }) }>.get();
    let logical = Choice::<{ identity_bool((true || 1usize / 0 == 5) as bool) }>.get();
    let inferred_char = Count::<{ id::<usize>((66 as char) as usize) }>.get();
    let same_char = Count::<{ id::<usize>(('D' as char) as usize) }>.get();
    println!("{} {} {} {} {} {} {} {} {} {}", Signed::<{ id::<i16>(-9) }>.get(), Count::<{ pick(13, 3usize) }>.get(), Choice::<{ identity_bool(true) }>.get(), Count::<{ width(1u64) }>.get(), named, compound, selected, logical, inferred_char, same_char);
    let borrowed = Count::<{ pick::<usize>(1, { let value: &usize = &2; *value }) }>.get();
    println!("{} {}", CharacterComparison([23]).0[0], borrowed);
    println!("{}", CharacterCastComparison([29]).0[0]);
    println!("{}", CharacterBounds([31]).0[0]);
}
