// A Command's Debug as std's on a Unix (cmake's `eprintln!("running: {:?}", cmd)` of a `&mut Command`): the directory,
// a cleared or trimmed environment, the variables set (by key), an arg0 beside the program, then the arguments (the
// directory, the program and arg0 as a C string's Debug, `"it\'s"`; the other arguments as an OsStr's, `"it's"`); and
// `env::join_paths`, whose error is a path that holds the separator
use std::env;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

fn shown(cmd: &mut Command) -> String {
    format!("{:?}", cmd)
}

fn main() {
    let mut c = Command::new("echo");
    c.arg("a b").arg("it's").arg("tab\there").arg("q\"uote");
    println!("{}", shown(&mut c));
    let mut d = Command::new("sh");
    d.env("ZED", "1").env("ALPHA", "x y").env_remove("PATH").current_dir("/tmp");
    println!("{:?}", d);
    let mut e = Command::new("ls");
    e.env_clear().env("K", "v").arg0("lister").arg("-l");
    println!("{:?}", e);
    println!("{:?}", Command::new("true"));
    let mut f = Command::new("it's");
    f.current_dir("d'r").arg0("a'0").arg("x'y").env("V", "it's");
    println!("{:?}", f);

    let paths = vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")];
    let joined = env::join_paths(&paths).unwrap();
    println!("{:?}", joined);
    let back: Vec<PathBuf> = env::split_paths(&joined).collect();
    println!("{:?}", back);
    println!("{:?}", env::join_paths(["a", "b", "c"].iter()));
    let err = env::join_paths(["a:b", "c"]).unwrap_err();
    println!("{} / {:?}", err, err);
    let empty: Vec<&str> = vec![];
    println!("{:?}", env::join_paths(empty));
}
