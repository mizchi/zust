// A glob of std::env brings its functions: `args` / `vars` / `join_paths` by their bare names, as values too
// (proptest's `lazy_just!(Args, args; Vars, vars)` makes `LazyJust::new(args)`)
mod sys {
    use std::env::*;
    use std::iter::once;

    pub fn arg_count() -> usize {
        let f: fn() -> Args = args;
        f().count() + args().skip(1).count()
    }

    pub fn has_vars() -> bool {
        let g: fn() -> Vars = vars;
        g().count() == vars().count()
    }

    pub fn joined() -> String {
        join_paths(once("/a").chain(once("/b"))).unwrap().into_string().unwrap()
    }

    pub fn bad_join() -> bool {
        join_paths(once("/a:b")).is_err()
    }
}

mod own {
    use std::env::*;

    // (an item of the module's own shadows the glob's)
    fn args() -> u32 {
        7
    }

    pub fn call() -> u32 {
        args() * 6
    }
}

fn main() {
    println!("{} {}", sys::arg_count(), sys::has_vars());
    println!("{} {}", sys::joined(), sys::bad_join());
    println!("{}", own::call());
}
