struct Source<'a> {
    bytes: &'a [u8],
    position: usize,
}

struct Destination<'a> {
    bytes: &'a mut [u8],
    position: usize,
}

struct Handle<'b, 'a> {
    dest: &'b mut Destination<'a>,
}

enum Read<'b, 'a> {
    Stop,
    Go((u8, Handle<'b, 'a>)),
}

impl<'a> Source<'a> {
    fn copy_ascii<'b>(&mut self, dest: &'b mut Destination<'a>) -> Read<'b, 'a> {
        if self.position == self.bytes.len() {
            return Read::Stop;
        }
        let value = self.bytes[self.position];
        self.position += 1;
        Read::Go((value, Handle { dest }))
    }

    fn advanced(&self) -> usize {
        self.position
    }
}

impl<'a, 'b> Handle<'b, 'a> {
    fn write(self, byte: u8) -> &'b mut Destination<'a> {
        self.dest.bytes[self.dest.position] = byte;
        self.dest.position += 1;
        self.dest
    }
}

fn copy(src: &[u8], dst: &mut [u8]) -> usize {
    let mut source = Source {
        bytes: src,
        position: 0,
    };
    let mut dest = Destination {
        bytes: dst,
        position: 0,
    };
    loop {
        match source.copy_ascii(&mut dest) {
            Read::Stop => return source.advanced(),
            Read::Go((byte, handle)) => {
                let next = handle.write(byte);
                if next.position == 3 {
                    return source.advanced();
                }
            }
        }
    }
}

fn main() {
    let mut dst = [0, 0, 0];
    let size = copy(&[1, 3, 8], &mut dst);
    println!("{} {:?}", size, dst);
}
