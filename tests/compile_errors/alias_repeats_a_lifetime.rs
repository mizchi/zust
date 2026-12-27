// `type Rd<'a> = Rr<Es<'a, u8>, &'a u16>`: the alias's one region goes to every place that names it.
struct Es<'a, E>(&'a u8, E);
struct Rr<R, T>(R, T);
type Rd<'a> = Rr<Es<'a, u8>, &'a u16>;
fn f<'a, 'b>(x: Rd<'a>, _m: &'b u8) -> Rd<'b> {
    x
}
fn main() {
    f(Rr(Es(&1, 1), &2), &1);
}
