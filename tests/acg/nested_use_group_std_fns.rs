// std free functions imported through nested use groups (`use std::{fs::{remove_file, ..}, ..}`) and renamed.
mod tf {
    use std::{
        fs::{remove_file, File},
        mem::{replace as put, swap},
    };
    pub fn gone() -> bool {
        remove_file("/nonexistent-zust-dir/x").is_err() && File::open("/nonexistent-zust-dir/x").is_err()
    }
    pub fn shuffle() -> (i32, i32, i32) {
        let (mut a, mut b) = (1, 2);
        swap(&mut a, &mut b);
        let old = put(&mut a, 9);
        (a, b, old)
    }
}

fn main() {
    println!("{}", tf::gone());
    println!("{:?}", tf::shuffle());
}
