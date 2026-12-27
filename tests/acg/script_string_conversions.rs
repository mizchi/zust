use std::ffi::OsString;
use std::path::PathBuf;

fn config(name: &str, files: &[u32]) {
    let choices = [
        (name, files, files),
        (&(String::from(name) + "_test"), files, &[]),
    ];
    for (name, inputs, extra) in choices {
        println!("{name} {} {}", inputs.len(), extra.len());
    }
}

fn main() {
    let params = ["abc", "-j"];
    let args: Vec<OsString> = params.iter().map(OsString::from).collect();
    let other = [PathBuf::from("input")];
    let files: Vec<OsString> = other.iter().map(OsString::from).collect();
    println!("{args:?} {files:?}");
    let opt = String::from("0");
    let s = "0";
    println!("{} {} {}", opt.eq("0"), opt.eq(&s), opt.ne("1"));
    config("core", &[2, 3]);
}
