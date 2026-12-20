fn main() {
    let mut s = String::from("abc");
    let substr = &mut s.as_mut_str()[1..];
    let ch = substr.chars().next().unwrap();
    let ch_len = ch.len_utf8();
    let num_bytes = substr.len() - ch_len;
    let ptr = substr.as_mut_ptr();
    unsafe {
        core::ptr::copy(ptr.add(ch_len) as *const u8, ptr, num_bytes);
    }
    println!("{}", s);
}
