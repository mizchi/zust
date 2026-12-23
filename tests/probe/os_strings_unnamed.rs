// The methods of an OsString the program never names (env::var_os, env::args_os), and fs::remove_dir without create_dir
fn main() {
    let n = std::env::args_os().skip(1).filter(|a| a.to_string_lossy().starts_with('-')).count();
    println!("{n}");
    println!("{}", std::env::var_os("PATH").map(|v| v.to_string_lossy().into_owned()).is_some());
    println!("{:?}", std::env::var_os("ZUST_NO_SUCH_VARIABLE").map(|v| v.as_encoded_bytes().len()));
    println!("{:?}", std::fs::remove_dir("/no/such/dir").map_err(|e| e.kind()));
}
