// std's inherent methods the prelude writes in terms of its own: NonNull, the cells, Option / Result, Vec, Duration,
// the atomics' pointer views, bool / char / float methods, the collections' capacity requests and std::net
use std::cell::{Cell, LazyCell, UnsafeCell};
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicUsize, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

fn main() {
    // NonNull
    let mut xs = [10i32, 20, 30, 40];
    let p = NonNull::from_mut(&mut xs[0]);
    unsafe {
        let q = p.add(3);
        println!("{} {} {} {}", q.offset_from(p), q.offset_from_unsigned(p), q.byte_offset_from(p), q.sub(1).read());
        p.offset(1).replace(21);
        p.swap(q);
        p.byte_add(8).copy_to(p.add(1), 1);
        println!("{:?} {}", xs, p.is_aligned());
    }
    let r = NonNull::from_ref(&xs[2]);
    println!("{}", r.addr().get() - NonNull::from_ref(&xs[0]).addr().get());

    // cells
    let a = Cell::new(1);
    let b = Cell::new(2);
    a.swap(&b);
    a.update(|x| x * 10);
    println!("{} {}", a.get(), b.get());
    let u = UnsafeCell::new(5);
    let old = unsafe { u.replace(6) };
    println!("{} {}", old, unsafe { *u.as_ref_unchecked() });
    let mut lazy = LazyCell::new(|| 7);
    println!("{:?}", LazyCell::get(&lazy));
    *LazyCell::force_mut(&mut lazy) += 1;
    println!("{:?}", LazyCell::get(&lazy));
    static LL: LazyLock<i32> = LazyLock::new(|| 3);
    println!("{:?} {}", LazyLock::get(&LL), *LL);
    let mut once = OnceLock::new();
    println!("{:?}", once.get_mut());
    once.set(4).unwrap();
    *once.get_mut().unwrap() += 1;
    println!("{}", once.wait());
    println!("{:?} {:?}", once.take(), once.get());

    // Option / Result
    println!("{} {}", Some(3).map_or_default(|x| x * 2), None::<i32>.map_or_default(|x| x * 2));
    println!("{:?} {:?}", Some((1, 'a')).unzip(), None::<(i32, char)>.unzip());
    println!("{:?} {:?}", Some(9).as_slice(), None::<i32>.as_slice());
    let ok: Result<Result<i32, String>, String> = Ok(Ok(1));
    let err: Result<i32, i32> = Err(8);
    println!("{:?} {} {}", ok.flatten(), err.expect_err("no"), err.map_or_default(|x| x + 1));

    // Vec
    let mut v = vec![1, 2, 3];
    println!("{:?} {:?}", v.pop_if(|x| *x > 5), v.pop_if(|x| *x == 3));
    *v.push_mut(9) += 1;
    *v.insert_mut(0, 5) -= 1;
    println!("{:?}", v);
    let flat = vec![[1, 2], [3, 4]].into_flattened();
    println!("{:?} {:?}", flat, Vec::from_fn(4, |i| i * i));
    let leaked: &mut [i32] = vec![7, 8].leak();
    leaked[0] = 6;
    println!("{:?}", leaked);

    // Duration
    println!("{:?} {:?} {:?}", Duration::from_mins(2), Duration::from_hours(1), Duration::from_nanos_u128(1_500_000_000));
    println!("{:?} {:?}", Duration::MAX.saturating_mul(2), Duration::from_secs(3).saturating_mul(2));
    println!("{:?} {:?}", Duration::from_secs(3).mul_f64(0.5), Duration::from_secs(3).div_f64(2.0));
    println!("{} {:?}", Duration::from_secs(3).div_duration_f64(Duration::from_millis(1500)), Duration::try_from_secs_f64(-1.0).is_err());

    // atomics
    let mut n = 5i32;
    let at = AtomicI32::from_mut(&mut n);
    at.fetch_add(2, Ordering::Relaxed);
    println!("{}", n);
    let mut ns = [1usize, 2, 3];
    let ats = AtomicUsize::from_mut_slice(&mut ns);
    ats[1].store(20, Ordering::Relaxed);
    let plain = AtomicUsize::get_mut_slice(ats);
    plain[2] = 30;
    println!("{:?}", ns);
    let ap = AtomicPtr::new(std::ptr::null_mut::<i32>());
    println!("{}", unsafe { (*ap.as_ptr()).is_null() });

    // bool / char / floats
    let mut t = true;
    t.toggle();
    println!("{} {:?} {:?}", t, true.ok_or(1), false.ok_or_else(|| 2));
    let mut units = [0u16; 2];
    println!("{} {} {:?}", char::MAX_LEN_UTF8, char::MAX_LEN_UTF16, 'a'.encode_utf16(&mut units));
    println!("{:?}", '😀'.encode_utf16(&mut units));
    println!("{} {} {}", 1.0f64.next_up() > 1.0, 0.0f64.next_down() < 0.0, 2.0f64.midpoint(4.0));
    println!("{} {} {}", 1.0f32.next_up() > 1.0, 0.0f32.next_up() > 0.0, 1.5f32.midpoint(2.5));
    println!("{} {}", 1.5f64.algebraic_add(2.0), 6.0f32.algebraic_div(4.0));

    // the collections
    let mut hs: HashSet<i32> = (1..=6).collect();
    hs.retain(|x| x % 2 == 0);
    let mut kept: Vec<i32> = hs.iter().copied().collect();
    kept.sort();
    println!("{:?} {:?} {}", kept, hs.take(&4), hs.len());
    let mut drained: Vec<i32> = hs.drain().collect();
    drained.sort();
    println!("{:?} {}", drained, hs.is_empty());
    let mut hm: HashMap<i32, i32> = HashMap::new();
    hm.try_reserve(4).unwrap();
    hm.shrink_to_fit();
    let mut heap = BinaryHeap::from(vec![3, 1, 2]);
    heap.reserve(2);
    println!("{} {}", heap.as_slice().len(), heap.peek().unwrap());
    let mut dq: VecDeque<i32> = VecDeque::from(vec![1, 2, 3]);
    println!("{:?} {:?}", dq.pop_front_if(|x| *x == 1), dq.pop_back_if(|x| *x == 2));
    *dq.push_back_mut(4) += 1;
    *dq.push_front_mut(0) -= 1;
    *dq.insert_mut(1, 7) += 1;
    println!("{:?}", dq);

    // std::net
    let v4 = Ipv4Addr::from_octets([192, 168, 1, 1]);
    println!("{} {} {} {}", v4.is_private(), v4.is_link_local(), Ipv4Addr::new(224, 0, 0, 1).is_multicast(), Ipv4Addr::BITS);
    println!("{} {}", Ipv4Addr::new(203, 0, 113, 9).is_documentation(), Ipv4Addr::BROADCAST.is_broadcast());
    let v6 = Ipv6Addr::from_segments([0xfe80, 0, 0, 0, 0, 0, 0, 1]);
    println!("{} {} {}", v6.is_unicast_link_local(), v6.is_unique_local(), Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1).is_multicast());
    println!("{:?} {:?}", v4.to_ipv6_mapped().to_ipv4(), v4.to_ipv6_mapped().to_canonical());
    println!("{:?}", IpAddr::V6(v4.to_ipv6_compatible()).to_canonical());
    let mut sa = SocketAddr::V4(SocketAddrV4::new(v4, 80));
    sa.set_ip(IpAddr::V6(Ipv6Addr::LOCALHOST));
    println!("{}", sa);
    let mut s6 = SocketAddrV6::new(Ipv6Addr::LOCALHOST, 1, 2, 3);
    s6.set_port(443);
    s6.set_flowinfo(5);
    s6.set_scope_id(6);
    println!("{} {} {}", s6.port(), s6.flowinfo(), s6.scope_id());
}
