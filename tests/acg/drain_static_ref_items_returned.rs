// A struct with no lifetime parameter holds only `'static` references (or ones its type arguments bring): its values
// drained out of a local Vec do not borrow the Vec, and are returned
struct Vtable {
    name: &'static str,
}

static VT: Vtable = Vtable { name: "core" };

struct Header {
    vtable: &'static Vtable,
}

struct Core {
    header: Header,
    n: usize,
}

struct Launch(Vec<(usize, Box<Core>)>);

fn create(size: usize) -> (usize, Launch) {
    let mut cores = Vec::with_capacity(size);
    for i in 0..size {
        cores.push(Box::new(Core { header: Header { vtable: &VT }, n: i * 2 }));
    }
    let mut launch = Launch(vec![]);
    for (index, core) in cores.drain(..).enumerate() {
        launch.0.push((index, core));
    }
    (size, launch)
}

fn main() {
    let (n, launch) = create(3);
    for (i, c) in &launch.0 {
        println!("{n} {i} {} {}", c.header.vtable.name, c.n);
    }
}
