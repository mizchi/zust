enum Standard {
    Upgrade,
}
enum Repr {
    Standard(Standard),
    Custom(StaticBytes),
}
struct Header {
    inner: Repr,
}
struct StaticBytes {
    ptr: *const u8,
    len: usize,
}

// Header::from_static stores pointers into immutable static strings.
unsafe impl Sync for StaticBytes {}

impl Standard {
    const fn from_bytes(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"upgrade" => Some(Self::Upgrade),
            _ => None,
        }
    }
}

const HEADER_CHARS: [u8; 256] = [1; 256];
impl Header {
    const fn from_static(text: &'static str) -> Self {
        let bytes = text.as_bytes();
        if let Some(header) = Standard::from_bytes(bytes) {
            return Self {
                inner: Repr::Standard(header),
            };
        }
        if bytes.is_empty() || bytes.len() > 64 || {
            let mut index = 0;
            loop {
                if index >= bytes.len() {
                    break false;
                } else if HEADER_CHARS[bytes[index] as usize] == 0 {
                    break true;
                }
                index += 1;
            }
        } {
            panic!("invalid header")
        }
        Self {
            inner: Repr::Custom(StaticBytes {
                ptr: bytes.as_ptr(),
                len: bytes.len(),
            }),
        }
    }
}

static CONNECTION_HEADERS: [Header; 2] = [
    Header::from_static("keep-alive"),
    Header::from_static("upgrade"),
];

struct FieldName<const N: usize>([u8; N]);

impl<const N: usize> FieldName<N> {
    const fn new(text: &str) -> Self {
        let input = text.as_bytes();
        let mut bytes = [0; N];
        let mut index = 0;
        while index < N {
            bytes[index] = input[index];
            index += 1;
        }
        Self(bytes)
    }

    const fn as_str(&self) -> &str {
        // The field contains the complete bytes of the input string.
        unsafe { str::from_utf8_unchecked(self.0.as_slice()) }
    }
}

static META_FIELD: &str = {
    const NAME: FieldName<6> = FieldName::new("status");
    NAME.as_str()
};

fn main() {
    assert_eq!(META_FIELD, "status");
    match &CONNECTION_HEADERS[0].inner {
        Repr::Custom(value) => {
            let bytes = unsafe { std::slice::from_raw_parts(value.ptr, value.len) };
            assert_eq!(bytes, b"keep-alive");
        }
        _ => panic!(),
    }
    assert!(matches!(
        &CONNECTION_HEADERS[1].inner,
        Repr::Standard(Standard::Upgrade)
    ));
}
