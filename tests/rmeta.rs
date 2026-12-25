//! ZUSTC_RMETA: a workspace's dependency crates' prepared interfaces (prep::rmeta). Their own test binary: the
//! environment it sets is the process's (one test, so no other test reads it meanwhile)
use std::path::Path;
use std::process::Command;

fn write(dir: &Path, files: &[(&str, &str)]) {
    let _ = std::fs::remove_dir_all(dir);
    for (p, t) in files {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }
}

/// The workspace's `app` built and run (out: the output directory, kept between builds)
fn build_and_run(dir: &Path, out: &str) -> String {
    let crates = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
    let out = dir.join(out);
    let mut s = zustc::session::Session::new(zustc::session::Options { jobs: 1, ..Default::default() });
    if let Err(e) = s.build_workspace(&crates, &out) {
        return format!("zustc: {e}");
    }
    let o = Command::new(out.join("app")).output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

const OPTS: &str = r#"
pub mod options {
    pub enum DefaultExpression { Inherit, Explicit(u32), Trait }
    pub fn f(d: &DefaultExpression) -> u32 {
        match d { DefaultExpression::Explicit(v) => *v, DefaultExpression::Inherit => 1, DefaultExpression::Trait => 2 }
    }
}

pub mod util {
    pub mod over_ride {
        use self::Override::*;
        pub enum Override<T> { Inherit, Explicit(T) }
        impl<T> Override<T> {
            pub fn get(self) -> Option<T> { match self { Explicit(v) => Some(v), Inherit => None } }
        }
        impl<T> From<Option<T>> for Override<T> {
            fn from(v: Option<T>) -> Self { match v { None => Inherit, Some(val) => Explicit(val) } }
        }
    }
    pub use self::over_ride::Override;
}

pub fn names(n: &'static [&'static str]) -> usize {
    match n.len() {
        0 => 0,
        k => k + 1,
    }
}

pub fn run() -> (Option<u8>, u32, usize) {
    let o: util::Override<u8> = Some(3).into();
    (o.get(), options::f(&options::DefaultExpression::Explicit(7)), names(&["a", "b"]))
}
"#;

/// Another crate's enum with the same variants, and a glob of its own (qualify_glob_variants: a dependency's text
/// does not depend on it)
const SHAPES: &str = r#"
pub enum Shape { Inherit, Explicit(u16) }
impl Shape {
    fn hidden(&self) -> u16 { 7 }
    pub fn code(&self) -> u16 {
        use self::Shape::*;
        match *self { Inherit => 0, Explicit(v) => v }
    }
}
"#;

#[test]
fn prepared_interfaces_build_as_the_full_preparation() {
    let dir = std::env::temp_dir().join(format!("zustc_rmeta_{}", std::process::id()));
    write(
        &dir,
        &[
            ("ws.txt", "lib opts opts.rs edition=2021\nlib shapes shapes.rs edition=2021\nbin app app.rs opts shapes edition=2021\n"),
            ("opts.rs", OPTS),
            ("shapes.rs", SHAPES),
            ("app.rs", "fn main() { println!(\"{:?} {}\", opts::run(), shapes::Shape::Explicit(5).code()); }\n"),
        ],
    );
    // SAFETY: this binary runs just this test. Reset the process
    // environment before the first build even on a verification CI job.
    unsafe {
        std::env::remove_var("ZUSTC_RMETA");
        std::env::remove_var("ZUSTC_RMETA_VERIFY");
    }
    let want = build_and_run(&dir, "full");
    assert_eq!(want, "(Some(3), 7, 3) 5\n");
    // SAFETY: as above
    unsafe { std::env::set_var("ZUSTC_RMETA", "0") };
    assert_eq!(build_and_run(&dir, "off"), want);
    for path in ["opts.rmeta", "shapes.rmeta"] {
        assert!(!dir.join("full").join(path).exists());
        assert!(!dir.join("off").join(path).exists());
    }
    // SAFETY: as above
    unsafe {
        std::env::set_var("ZUSTC_RMETA", "1");
        std::env::set_var("ZUSTC_RMETA_VERIFY", "1");
    }
    // (made, then read back from out/<name>.rmeta)
    assert_eq!(build_and_run(&dir, "rmeta"), want);
    assert!(dir.join("rmeta/opts.rmeta").exists() && dir.join("rmeta/shapes.rmeta").exists());
    std::fs::write(dir.join("app.rs"), "fn main() { println!(\"{:?} {}!\", opts::run(), shapes::Shape::Inherit.code()); }\n").unwrap();
    assert_eq!(build_and_run(&dir, "rmeta"), "(Some(3), 7, 3) 0!\n");
    // Only the verifier may see all private methods. The compiler
    // consumes the usual pruned input in both modes.
    let check_hidden = |out: &str| {
        let manifest = zustc::session::read_workspace(&dir.join("ws.txt")).unwrap();
        let mut s = zustc::session::Session::new(zustc::session::Options::default());
        let src = "fn main() { shapes::Shape::Explicit(2).hidden(); }\n";
        let result = s.check_workspace_with(&manifest, &dir.join(out), vec![], None, &[(dir.join("app.rs"), src.into())]).unwrap();
        let errors: Vec<_> = result.iter().flat_map(|c| &c.errors).collect();
        assert!(errors.iter().any(|e| e.contains("method `hidden` is private (E0624)")), "{errors:?}");
    };
    check_hidden("checked");
    // SAFETY: as above
    unsafe { std::env::remove_var("ZUSTC_RMETA_VERIFY") };
    check_hidden("unchecked");
    assert_eq!(build_and_run(&dir, "pruned"), "(Some(3), 7, 3) 0!\n");
    std::fs::write(dir.join("app.rs"), "fn main() { println!(\"{:?} {}?\", opts::run(), shapes::Shape::Explicit(9).code()); }\n").unwrap();
    assert_eq!(build_and_run(&dir, "pruned"), "(Some(3), 7, 3) 9?\n");
    let _ = std::fs::remove_dir_all(&dir);
}
