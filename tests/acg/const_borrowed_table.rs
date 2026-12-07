use std::ptr::NonNull;

struct Table(NonNull<[u8]>);

impl Table {
    const fn from_bytes(bytes: &'static [u8]) -> Self {
        let ptr = bytes as *const [u8] as *mut [u8];
        Self(unsafe { NonNull::new_unchecked(ptr) })
    }

    fn at(&self, index: usize) -> u8 {
        unsafe { self.0.as_ref()[index] }
    }
}

enum Data {
    Table(Table),
}

struct Baked;
impl Baked {
    const BYTES: &'static Data = &Data::Table(Table::from_bytes(b"hello"));
}

trait Mark {
    const DATA: &'static Data;
}

struct Marker;
impl Mark for Marker {
    const DATA: &'static Data = &Baked::BYTES;
}

#[inline(never)]
fn get<M: Mark>() -> &'static Data {
    M::DATA
}

#[inline(never)]
fn churn(seed: u8) -> u8 {
    let mut words = [0u8; 2048];
    let mut i = 0;
    while i < words.len() {
        words[i] = seed.wrapping_add(i as u8);
        i += 1;
    }
    words[1023]
}

#[repr(transparent)]
#[derive(Clone, Copy)]
struct Pair([u8; 2]);

trait Element {
    type Repr;
}

impl Element for u8 {
    type Repr = Pair;
}

#[repr(transparent)]
#[derive(Clone, Copy)]
struct Octet(u8);

impl Element for i8 {
    type Repr = Octet;
}

struct Packed<T: Element>(NonNull<[T::Repr]>);

impl<T: Element> Packed<T> {
    const fn from_bytes(bytes: &'static [u8]) -> Self {
        let slice = unsafe {
            core::slice::from_raw_parts(
                bytes.as_ptr() as *const T::Repr,
                bytes.len() / core::mem::size_of::<T::Repr>(),
            )
        };
        let pointer = slice as *const [_] as *mut [_];
        Self(unsafe { NonNull::new_unchecked(pointer) })
    }
}

const PACKED: &Packed<u8> = &Packed::from_bytes(b"cdef");
const OCTETS: &Packed<i8> = &Packed::from_bytes(b"fg");

#[inline(never)]
fn octets() -> &'static Packed<i8> {
    OCTETS
}

struct Fields {
    replaced: &'static str,
    inherited: &'static str,
    count: u8,
}

const ORIGINAL: Fields = Fields { replaced: "old", inherited: "kept", count: 2 };
const UPDATED: &Fields = &Fields { replaced: "new", ..ORIGINAL };

const DURATION: &std::time::Duration = &std::time::Duration::from_millis(1500);

struct Bits { widened: u16 }

const fn make_bits() -> Bits {
    let bits: u8 = 255;
    Bits { widened: (!bits) as u16 }
}

const BITS: &Bits = &make_bits();

const fn from_bits(bits: u8) -> Bits {
    Bits { widened: (!bits) as u16 }
}

const FROM_BITS: &Bits = &from_bits(255);

struct Inferred { widened: u16, byte: u8 }

const fn infer_bits() -> Inferred {
    let bits = 255;
    Inferred { widened: (!bits) as u16, byte: bits }
}

const INFERRED: &Inferred = &infer_bits();

struct Fraction { value: f64 }

const PRECISION: &Fraction = &Fraction { value: (16_777_217.0f64 as f32) as f64 };

enum Choice {
    Value(u8),
    Other,
}

struct Factory;

impl Factory {
    #[allow(non_snake_case)]
    const fn Value(_: u8) -> Choice {
        Choice::Other
    }
}

const FACTORY_CHOICE: &Choice = &Factory::Value(7);
const DIRECT_CHOICE: &Choice = &Choice::Value(11);

struct Pointer {
    bytes: *const u8,
}

const POINTER: &Pointer = &Pointer { bytes: &0x1234u16 as *const u16 as *const u8 };

type Rounded = f32;

const ROUNDED: &Bits = &Bits { widened: ((16_777_217u32 as Rounded) as u32 - 16_777_215) as u16 };

fn main() {
    let first = get::<Marker>();
    let octets = octets();
    let seed = churn(7);
    let Data::Table(table) = first;
    println!("{} {}", seed, table.at(1));
    let pair = unsafe { PACKED.0.as_ref()[1] };
    println!("{:?} {}", pair.0, unsafe { octets.0.as_ref()[1].0 });
    println!("{} {} {}", UPDATED.replaced, UPDATED.inherited, UPDATED.count);
    println!("{} {}", DURATION.as_secs(), DURATION.subsec_nanos());
    println!("{} {}", BITS.widened, FROM_BITS.widened);
    println!("{} {}", INFERRED.widened, INFERRED.byte);
    println!("{}", PRECISION.value as u64);
    println!("{}", matches!(FACTORY_CHOICE, Choice::Other));
    if let Choice::Value(value) = DIRECT_CHOICE {
        println!("{}", value);
    }
    let bytes = unsafe { core::slice::from_raw_parts(POINTER.bytes, 2) };
    println!("{bytes:?}");
    println!("{}", ROUNDED.widened);
}
