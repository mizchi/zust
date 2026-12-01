// Array layouts need the widths of their length constants before normal type resolution.
type Len<T = usize> = T;
type DefaultByte = u8;
type Byte<T = DefaultByte> = Len<T>;

const N: Len = !0 >> 63;
const BYTE: Byte = !0 >> 7;
const EXPLICIT: Len<u16> = !0 >> 15;
const TUPLE: (Byte, Len) = (!0, !0);
const ARRAY: [Byte; 1] = [!0];
struct S([u8; N]);
struct FromTuple([u8; (TUPLE.0 >> 7) as usize]);
struct FromArray([u8; (ARRAY[0] >> 7) as usize]);

fn main() {
    let s = S([7; N]);
    println!("{} {} {} {}", N, s.0.len(), BYTE, EXPLICIT);
    println!("{} {}", FromTuple([0]).0.len(), FromArray([0]).0.len());
}
