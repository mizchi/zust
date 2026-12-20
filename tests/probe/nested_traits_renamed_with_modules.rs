// Two fns' nested `trait T`, which the hoisting renames `T__h1` / `T__h3`, beside a module: each fn's method calls
// find their trait in scope, as the source writes it (`T`, not `h1`)
mod c { pub fn f() {} }
struct L;
fn a() { trait T { fn x(&self) -> u32 { 1 } } impl T for L {} println!("{}", L.x()); }
fn b() { trait T { fn y(&self) -> u32 { 2 } } impl T for L {} println!("{}", L.y()); }
fn main() { a(); b(); }
