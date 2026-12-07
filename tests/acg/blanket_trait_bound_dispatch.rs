struct Bytes([u8; 2]);
impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

trait Update {
    fn update(&mut self, input: &[u8]);
}

trait Digest {
    fn update(&mut self, input: impl AsRef<[u8]>);
}

impl<T: Update> Digest for T {
    fn update(&mut self, input: impl AsRef<[u8]>) {
        Update::update(self, input.as_ref());
    }
}

struct Sum(u8);
impl Update for Sum {
    fn update(&mut self, input: &[u8]) {
        self.0 += input[0] + input[1];
    }
}

struct Mac<D> {
    digest: D,
}

impl<D: Digest> Mac<D> {
    fn add(&mut self) {
        self.digest.update(Bytes([1, 2]));
    }
}

fn main() {
    let mut mac = Mac { digest: Sum(9) };
    mac.add();
    println!("{}", mac.digest.0);
    Update::update(&mut mac.digest, &[4, 5]);
    println!("{}", mac.digest.0);
}
