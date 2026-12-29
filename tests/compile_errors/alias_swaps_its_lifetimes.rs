// `type Sw<'a, 'b> = Pp<'b, 'a>`: the alias's arguments go where its target names them.
struct Pp<'a, 'b>(&'a u8, &'b u8);
type Sw<'a, 'b> = Pp<'b, 'a>;
fn c<'a, 'b>(x: Sw<'a, 'b>) -> (&'a u8, &'b u8) {
    (x.0, x.1)
}
fn main() {
    c(Pp(&1, &1));
}
