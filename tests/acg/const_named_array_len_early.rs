mod crypto {
    pub mod hash {
        pub struct Output {
            pub bytes: [u8; Self::MAX_LEN],
        }

        impl Output {
            pub const MAX_LEN: usize = 64;
        }
    }
}

mod handshake {
    use crate::crypto::hash;

    const HEADER: &[u8; 3] = b"tls";
    const MARKERS: [u16; 2] = [11, 13];
    const SIZE: usize = 64 + HEADER.len() + hash::Output::MAX_LEN + MARKERS.len();

    pub struct Message {
        pub bytes: [u8; SIZE],
    }

    impl Message {
        pub fn new() -> Self {
            Self { bytes: [1; SIZE] }
        }
    }
}

fn main() {
    let output = crypto::hash::Output { bytes: [0; 64] };
    println!("{} {}", output.bytes.len(), handshake::Message::new().bytes.len());
}
