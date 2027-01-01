use std::ops::{Deref, DerefMut};

struct Own(Vec<u8>);

impl Deref for Own {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

impl DerefMut for Own {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}

fn clear(own: &Own) {
    **own = vec![];
}

fn main() {
    let own = Own(vec![1]);
    clear(&own);
    println!("{}", own.len());
}
