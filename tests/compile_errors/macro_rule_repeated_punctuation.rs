macro_rules! bad { () => { let y = 1; let x = ; } }
fn main() { bad!{} }
