// A struct that globs bring from deeper down than a fn of its name (libc's `struct sysinfo` / `struct stat` beside
// unix's `fn sysinfo` / `fn stat`, nix's `struct SysInfo(libc::sysinfo);`, #254): a tuple struct's field, a variant's
// field and a struct literal's name are the struct, a call the fn
mod libc {
    mod unix {
        mod linux_like {
            mod gnu {
                #[repr(C)]
                #[derive(Copy, Clone, Debug, PartialEq)]
                pub struct sysinfo {
                    pub uptime: i64,
                    pub loads: [u64; 3],
                }
            }
            pub use self::gnu::*;
        }
        pub use self::linux_like::*;
        pub unsafe fn sysinfo(info: *mut sysinfo) -> i32 {
            unsafe {
                (*info).uptime = 42;
                (*info).loads = [1, 2, 3];
            }
            0
        }
    }
    pub use self::unix::*;
}

#[derive(Copy, Clone, Debug, PartialEq)]
#[repr(transparent)]
pub struct SysInfo(libc::sysinfo);

#[derive(Debug)]
pub enum Info<T> {
    Raw(T, libc::sysinfo),
    Empty,
}

pub fn sysinfo() -> SysInfo {
    let mut info = std::mem::MaybeUninit::uninit();
    let res = unsafe { libc::sysinfo(info.as_mut_ptr()) };
    assert_eq!(res, 0);
    SysInfo(unsafe { info.assume_init() })
}

fn main() {
    let s = sysinfo();
    println!("{} {:?}", s.0.uptime, s.0.loads);
    let blank = libc::sysinfo { uptime: 0, loads: [0; 3] };
    let i = Info::Raw(7u8, blank);
    println!("{:?}", i);
    if let Info::Raw(_, b) = i {
        println!("{}", b == s.0);
    }
    let e: Info<u8> = Info::Empty;
    println!("{:?}", e);
}
