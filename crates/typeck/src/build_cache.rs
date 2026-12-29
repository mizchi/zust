//! The session's cache (on disk, `<output>.cache`), without external crates (zstd):
//! - key: a 128-bit hash (the low 64 bits are written to the file)
//! - value: an item's summary, or a fn's machine code + symbolic relocations (acg::Blob; callee instances are written as (original fn name, type arguments))
//! - saving writes only the entries this build used (old ones disappear naturally)
//!
//! The serialization of Blob is also used to receive compilation results from forked child processes (session's parallelization).

use std::sync::Mutex;

use crate::acg::{Blob, BlobReloc, DataSym, Target};
use crate::fxhash::FxMap;
use crate::program::{CloFact, CloRg, Insts, Program};

pub use crate::key::{Key, KeyHasher};

const MAGIC: &[u8; 8] = b"CRCD0009";

unsafe extern "C" {
    #[link_name = "rename"]
    fn c_rename(old: *const u8, new: *const u8) -> i32;
    #[link_name = "getpid"]
    fn c_getpid() -> i32;
}

/// The cache file: MAGIC, number of entries (varint), (low 64 bits of the key, length (varint), contents) *, and the
/// segments appended to it (append), each a number of entries and the entries
/// (shared: a clone is another handle to the same bytes, read on another thread, Session::prefetch_summaries)
#[derive(Clone)]
pub struct BuildCache {
    data: std::sync::Arc<Vec<u8>>,
    index: std::sync::Arc<FxMap<u64, (usize, usize)>>,
    append_budget: usize,
}

pub struct Rd<'a> {
    pub d: &'a [u8],
    pub pos: usize,
}

impl Rd<'_> {
    pub fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.d.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(s)
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(b[0] as u16 | (b[1] as u16) << 8)
    }
    pub fn u64(&mut self) -> Option<u64> {
        let b = self.take(8)?;
        let mut v = 0u64;
        for i in 0..8 {
            v |= (b[i] as u64) << (8 * i);
        }
        Some(v)
    }
    // Lengths, flags and small offsets in a blob usually fit in a
    // single byte. Keep only that case inline at each field read.
    #[inline]
    pub fn uv(&mut self) -> Option<u64> {
        let first = self.u8()?;
        if first < 128 { Some(first as u64) } else { self.uv_tail(first) }
    }
    #[inline(never)]
    fn uv_tail(&mut self, first: u8) -> Option<u64> {
        let mut v = (first & 0x7f) as u64;
        let mut sh = 7;
        loop {
            let b = self.u8()?;
            v |= ((b & 0x7F) as u64) << sh;
            if b < 0x80 {
                return Some(v);
            }
            sh += 7;
            if sh > 63 {
                return None;
            }
        }
    }
    pub fn sv(&mut self) -> Option<i64> {
        let u = self.uv()?;
        Some((u >> 1) as i64 ^ -((u & 1) as i64))
    }
}

/// An unsigned variable-length integer (7 bits at a time, the high bit marks a continuation)
pub fn put_uv(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// A signed (zigzag) variable-length integer
pub fn put_sv(out: &mut Vec<u8>, v: i64) {
    put_uv(out, ((v << 1) ^ (v >> 63)) as u64);
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_uv(out, b.len() as u64);
    out.extend_from_slice(b);
}

// Large object caches contain many similar records, e.g. instances of
// one function with different symbol names. Within each group of equal
// lengths, store the bytes that differ from the preceding value. Keys
// stay independent and a cache miss never has to materialize a chain.
const PACKED: &[u8; 8] = b"CRCP0001";
const MAX_PACKED: usize = 64 * 1024 * 1024;

fn write_delta(out: &mut Vec<u8>, old: &[u8], new: &[u8]) {
    let mark = out.len();
    out.push(0);
    let mut runs = 0u8;
    let mut start = 0;
    let mut i = 0;
    while i < new.len() {
        while i + 8 <= new.len() && old[i..i + 8] == new[i..i + 8] {
            i += 8;
        }
        while i < new.len() && old[i] == new[i] {
            i += 1;
        }
        if i == new.len() {
            break;
        }
        if runs == 254 || out.len() - mark >= new.len() {
            out.truncate(mark + 1);
            out.extend_from_slice(new);
            return;
        }
        let gap = i - start;
        let at = i;
        i += 1;
        while i < new.len() && i - at < 4 && old[i] != new[i] {
            i += 1;
        }
        // The upper two bits encode 1..4 literal bytes. Larger skips
        // have a variable-length extension.
        out.push((((i - at - 1) << 6) | gap.min(63)) as u8);
        if gap >= 63 {
            put_uv(out, (gap - 63) as u64);
        }
        out.extend_from_slice(&new[at..i]);
        runs += 1;
        start = i;
    }
    out[mark] = runs + 1;
}

// The scalar memcmp in musl walks long runs of identical instructions
// byte by byte. Compare full blocks for equality first, keeping the same
// lexicographic order within the first differing block and the tail.
fn compare_payloads(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let length = a.len().cmp(&b.len());
    if !length.is_eq() {
        return length;
    }
    if cfg!(target_env = "musl") {
        let (left, tail_a) = a.as_chunks::<16>();
        let (right, tail_b) = b.as_chunks::<16>();
        for (x, y) in left.iter().zip(right) {
            if x != y {
                return x.cmp(y);
            }
        }
        tail_a.cmp(tail_b)
    } else {
        a.cmp(b)
    }
}

fn pack(entries: &mut [(Key, &[u8])], size: usize) -> Vec<u8> {
    // A delta is relative to the preceding entry. Group equal-sized
    // blobs by common prefix too, so interleaved instantiations of the
    // same length do not pay for an unrelated body at every step.
    entries.sort_unstable_by(|a, b| compare_payloads(a.1, b.1));
    let mut out = Vec::with_capacity(size / 4);
    out.extend_from_slice(PACKED);
    out.extend_from_slice(&(size as u64).to_le_bytes());
    put_uv(&mut out, entries.len() as u64);
    let mut left = &entries[..];
    while !left.is_empty() {
        let len = left[0].1.len();
        let n = left.iter().take_while(|e| e.1.len() == len).count();
        put_uv(&mut out, len as u64);
        put_uv(&mut out, n as u64);
        for i in 0..n {
            let (k, v) = left[i];
            out.extend_from_slice(&(k as u64).to_le_bytes());
            if i == 0 {
                out.extend_from_slice(v);
            } else {
                write_delta(&mut out, left[i - 1].1, v);
            }
        }
        left = &left[n..];
    }
    let key = crate::key::text_key(&out);
    out.extend_from_slice(&key.to_le_bytes());
    out
}

fn unpack(r: &mut Rd<'_>, idx: &mut FxMap<u64, (usize, usize)>) -> Option<Vec<u8>> {
    let size = usize::try_from(r.u64()?).ok()?;
    let mut remaining = usize::try_from(r.uv()?).ok()?;
    if size > MAX_PACKED || remaining > r.d.len() / 8 {
        return None;
    }
    let mut data = Vec::with_capacity(size.min(r.d.len().saturating_mul(8)));
    idx.reserve(remaining.min(1 << 20));
    while remaining != 0 {
        let len = usize::try_from(r.uv()?).ok()?;
        let n = usize::try_from(r.uv()?).ok()?;
        if n == 0 || n > remaining || len > (size - data.len()) / n {
            return None;
        }
        for i in 0..n {
            let key = r.u64()?;
            let from = data.len();
            let runs = if i == 0 { 0 } else { r.u8()? };
            if runs == 0 {
                data.extend_from_slice(r.take(len)?);
            } else {
                data.extend_from_within(from - len..from);
                let mut at = from;
                for _ in 1..runs {
                    let code = r.u8()? as usize;
                    let skip = code & 63;
                    at += skip;
                    if skip == 63 {
                        at = at.checked_add(usize::try_from(r.uv()?).ok()?)?;
                    }
                    let bytes = (code >> 6) + 1;
                    data.get_mut(at..)?.get_mut(..bytes)?.copy_from_slice(r.take(bytes)?);
                    at += bytes;
                }
            }
            idx.insert(key, (from, data.len()));
        }
        remaining -= n;
    }
    let key = crate::key::text_key(&r.d[..r.pos]);
    if data.len() != size || r.take(16)? != key.to_le_bytes() {
        return None;
    }
    Some(data)
}

impl BuildCache {
    pub fn empty() -> BuildCache {
        BuildCache { data: Default::default(), index: Default::default(), append_budget: 0 }
    }

    /// Reads the file (empty if it cannot be read or has a different format)
    pub fn open(path: &std::path::Path) -> BuildCache {
        let data = std::fs::read(path).unwrap_or_default();
        let mut c = BuildCache::empty();
        if data.starts_with(PACKED) {
            let mut r = Rd { d: &data, pos: 8 };
            let mut idx = FxMap::default();
            let Some(mut decoded) = unpack(&mut r, &mut idx) else { return c };
            // Appended segments have the usual uncompressed representation.
            let pos = decoded.len();
            decoded.extend_from_slice(&data[r.pos..]);
            let mut tail = Rd { d: &decoded, pos };
            c.append_budget = (r.pos / 10).saturating_sub(data.len() - r.pos);
            while tail.pos < decoded.len() {
                if !read_segment(&mut tail, &mut idx) {
                    c.append_budget = 0;
                    break;
                }
            }
            c.index = std::sync::Arc::new(idx);
            c.data = std::sync::Arc::new(decoded);
            return c;
        }
        if data.len() < 8 || &data[..8] != MAGIC {
            return c;
        }
        let mut r = Rd { d: &data, pos: 8 };
        let mut idx = FxMap::default();
        if !read_segment(&mut r, &mut idx) {
            return c;
        }
        // (the segments appended to it (append), each read whole or not at all: one cut short is being written, or its
        // writer stopped. A later segment's entry of a key is the one kept)
        while r.pos < data.len() && read_segment(&mut r, &mut idx) {}
        c.index = std::sync::Arc::new(idx);
        c.data = std::sync::Arc::new(data);
        c
    }

    /// Limit accumulated edits to a tenth of the compact snapshot.
    /// Repack on a large change, truncated append or disk format change.
    pub fn append_budget(&self) -> usize {
        self.append_budget
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Appends entries to the file at path as a segment of its own (the number of entries, then the entries as save
    /// writes them), in one write: for a few entries beside many kept, as a failed build's (the file must be there,
    /// and is what save wrote, with its segments). The number of bytes written
    pub fn append(path: &std::path::Path, entries: &[(Key, &[u8])]) -> Result<usize, String> {
        use std::io::Write;
        let mut out = vec![];
        put_uv(&mut out, entries.len() as u64);
        for (k, b) in entries {
            out.extend_from_slice(&(*k as u64).to_le_bytes());
            put_bytes(&mut out, b);
        }
        let mut f = std::fs::OpenOptions::new().append(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        f.write_all(&out).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(out.len())
    }

    /// The keys of every entry (the low 64 bits a key is written with: get finds each)
    pub fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.index.keys().map(|&k| k as Key)
    }

    pub fn get(&self, key: Key) -> Option<&[u8]> {
        let &(s, e) = self.index.get(&(key as u64))?;
        Some(&self.data[s..e])
    }

    /// Writes the entries (to a temporary file, then rename, after the old file is removed). The number of bytes written
    /// (the temporary file's name is per process: if another zustc saving to the same output at the same time kept writing to the file after it was renamed,
    ///  the reader could accept a mix of the two writes; formal/tla/CacheSave.tla)
    pub fn save(path: &std::path::Path, entries: &[(Key, &[u8])]) -> Result<usize, String> {
        let mut out = MAGIC.to_vec();
        put_uv(&mut out, entries.len() as u64);
        for (k, b) in entries {
            out.extend_from_slice(&(*k as u64).to_le_bytes());
            put_bytes(&mut out, b);
        }
        Self::write(path, out)
    }

    /// The command-line compiler's final save. It has no more lookups
    /// to do and can group the entries in place.
    pub fn save_compact(path: &std::path::Path, entries: &mut [(Key, &[u8])]) -> Result<usize, String> {
        if entries.len() >= 256 {
            let size: usize = entries.iter().map(|e| e.1.len()).sum();
            if (128 * 1024..=MAX_PACKED).contains(&size) {
                let packed = pack(entries, size);
                if packed.len() < size {
                    return Self::write(path, packed);
                }
            }
        }
        Self::save(path, entries)
    }

    fn write(path: &std::path::Path, out: Vec<u8>) -> Result<usize, String> {
        // SAFETY: getpid takes no arguments and does not fail
        let tmp = format!("{}.{}.tmp", path.display(), unsafe { c_getpid() });
        if let Err(e) = crate::fsw::write(&tmp, &out) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{tmp}: {e}"));
        }
        // (the old file removed first: a rename onto a file that has data waits for the disk on ext4 (crate::fsw); a
        // reader between the two finds no cache)
        let _ = std::fs::remove_file(path);
        let a = format!("{tmp}\0");
        let b = format!("{}\0", path.display());
        // SAFETY: both are NUL-terminated strings
        let r = unsafe { c_rename(a.as_bytes().as_ptr(), b.as_bytes().as_ptr()) };
        if r != 0 {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: rename failed", path.display()));
        }
        Ok(out.len())
    }
}

/// Reads a segment of a cache file into idx (its number of entries, then each: the key's low 64 bits, the length, the
/// bytes): false, idx as it was, if it is cut short
fn read_segment(r: &mut Rd<'_>, idx: &mut FxMap<u64, (usize, usize)>) -> bool {
    let Some(n) = r.uv() else { return false };
    let mut seg = Vec::with_capacity((n as usize).min(1 << 20));
    for _ in 0..n {
        let (Some(k), Some(len)) = (r.u64(), r.uv()) else { return false };
        let start = r.pos;
        if r.take(len as usize).is_none() {
            return false;
        }
        seg.push((k, (start, start + len as usize)));
    }
    idx.extend(seg);
    true
}

// Calls in the panic runtime and formatting code repeat the same long names
// in every cached function. A single high byte is never a UTF-8 name, so older
// readers reject the blob as a miss and we can still read literal names.
// These codes are part of the cache format. Keep existing assignments stable.
macro_rules! short_names {
    ($($code:literal => $name:literal,)+) => {
        fn put_name(out: &mut Vec<u8>, name: &str) {
            let code = match name {
                $($name => $code,)+
                _ => return put_bytes(out, name.as_bytes()),
            };
            out.extend_from_slice(&[1, code]);
        }

        fn short_name(code: u8) -> Option<&'static str> {
            match code {
                $($code => Some($name),)+
                _ => None,
            }
        }
    };
}

short_names! {
    128 => "__exr_tab_uv", 129 => "__exr_err_str", 130 => "__exr_err_num",
    131 => "__exr_write", 132 => "__exr_trap_search", 133 => "__exr_fflush",
    134 => "__exr_panic_tail", 135 => "__exr_panic_head_at", 136 => "__exr_on_trap",
    137 => "__exr_sigaction", 138 => "__exr_exit", 139 => "__exr_tab_file",
    140 => "__exr_try_hook", 141 => "__exr_panic_index", 142 => "__exr_panic_fmt",
    143 => "__exr_rt_init", 144 => "__exr_caller_file", 145 => "__exr_malloc",
    146 => "__exr_free", 147 => "__exr_realloc", 148 => "__exr_drop_in_place",
    149 => "__exr_display", 150 => "__exr_debug", 151 => "__exr_fmt_lit",
    152 => "__exr_fmt_int", 153 => "__exr_fmt_str", 154 => "__exr_fmt_str_debug",
    155 => "__exr_fmt_char_debug", 156 => "__exr_fmt_char", 157 => "__exr_fmt_bool",
    158 => "__exr_fmt_spec", 159 => "__exr_formatter", 160 => "__exr_string_cap",
    161 => "__exr_dbg_begin", 162 => "__exr_dbg_end", 163 => "__exr_dbg_item",
    164 => "__exr_dbg_item_end", 165 => "__exr_memcpy", 166 => "__exr_memset",
    167 => "__exr_pad", 168 => "__exr_escape", 169 => "__exr_fmt_ok",
    170 => "__exr_push_unicode_escape", 171 => "__exr_char_read_u24", 172 => "__exr_needs_debug_escape",
    173 => "__exr_decode_at", 174 => "__exr_char_properties", 175 => "__exr_debug_escape_properties",
    176 => "__exr_debug_escape_index", 177 => "String::new", 178 => "String::push",
    179 => "String::push_str", 180 => "String::as_str", 181 => "String::from",
    182 => "String::with_capacity", 183 => "Vec::new", 184 => "Vec::push",
    185 => "Vec::reserve", 186 => "Vec::with_capacity", 187 => "Vec::len",
    188 => "Vec::pop", 189 => "Vec::as_slice", 190 => "__EXR_KIND_MSG",
    191 => "__EXR_KIND_OFF", 192 => "__EXR_THREAD_HOOK", 193 => "__EXR_TRAP_TABLE",
    194 => "__EXR_CALLER", 195 => "__EXR_CALLER_TAB", 196 => "__EXR_EXE_TABLE",
    197 => "__EXR_SA", 198 => "__EXR_PANIC_DISPATCH",
}

/// A reference to a fn: an ordinary fn by name (tag 0), an instance by (original fn name, type arguments) (tag 2), an empty vtable slot (tag 6), a vtable's number entry (tag 7)
fn put_func(out: &mut Vec<u8>, id: u32, prog: &Program, insts: &Insts) {
    if id == u32::MAX {
        out.push(6);
        return;
    }
    // (a vtable's size or alignment entry: the number)
    if let Some(n) = crate::acg::vt_lit(id) {
        out.push(7);
        put_uv(out, n);
        return;
    }
    // (a member of an overload group, `String::from` of the prelude's `impl String` beside a crate's `impl From<OsStr>
    // for OsString` (OsString being String here): its symbol too, which tells the members apart. Their names, `X` and
    // `X#1`.., are numbered in the order of a build's items, so another crate's build, reading the blob from the cache,
    // has other fns of them: clap's `__CowStr::into_owned`, compiled in anstyle's build, called `OsString::from(OsStr)`
    // with a &str in clap_builder's)
    let symbol_of = |base: u32| overloaded(prog, base).then(|| prog.sigs[base as usize].symbol.as_bytes());
    match insts.get(id) {
        None => {
            let symbol = symbol_of(id);
            out.push(if symbol.is_some() { 10 } else { 0 });
            put_name(out, &prog.names[id as usize]);
            if let Some(symbol) = symbol {
                put_bytes(out, symbol);
            }
        }
        Some(inst) => {
            let symbol = symbol_of(inst.base);
            out.push(match (inst.once, symbol.is_some()) {
                (true, false) => 8,
                (false, false) => 2,
                (true, true) => 12,
                (false, true) => 11,
            });
            put_name(out, &prog.names[inst.base as usize]);
            if let Some(symbol) = symbol {
                put_bytes(out, symbol);
            }
            out.push(inst.args.len() as u8);
            for &t in &inst.args {
                crate::types_enc::put_ty(out, &prog.with_placeholder_names(|| prog.ty_syn(t)));
            }
        }
    }
}

/// The fns of id's overload group (by its name, without an overload suffix `#1`)
fn overload_group(prog: &Program, id: u32) -> &[u32] {
    let name = &prog.names[id as usize];
    // (one lookup for a name without an overload suffix, as most are)
    // (the suffix found by its byte: a loop that stays inline, where split_once's char searcher is a call in some
    // builds and not in others, 0.2% of an edit build)
    let group = match name.bytes().position(|b| b == b'#') {
        Some(i) => prog.overloads.get(name).or_else(|| prog.overloads.get(&name[..i])),
        None => prog.overloads.get(name),
    };
    group.map_or(&[][..], Vec::as_slice)
}

fn overloaded(prog: &Program, id: u32) -> bool {
    overload_group(prog, id).len() > 1
}

fn get_name<'a>(r: &mut Rd<'a>) -> Option<&'a str> {
    let n = r.uv()? as usize;
    let s = r.d.get(r.pos..r.pos + n)?;
    r.pos += n;
    if n == 1 && s[0] >= 128 {
        return short_name(s[0]);
    }
    std::str::from_utf8(s).ok()
}

/// The inverse of put_func (after the tag has been read). Instances are requested again from insts (pushed onto pending)
fn get_func(r: &mut Rd, tag: u8, prog: &Program, insts: &Mutex<Insts>) -> Option<u32> {
    if tag == 6 {
        return Some(u32::MAX);
    }
    if tag == 7 {
        return Some(crate::acg::VT_LIT | r.uv()? as u32);
    }
    let name = get_name(r)?;
    let mut id = *prog.index.get(name)?;
    // (a member of an overload group: the one of the symbol written)
    let tag = match tag {
        10 | 11 | 12 => {
            let symbol = get_name(r)?;
            id = overload_group(prog, id).iter().copied().find(|&c| prog.sigs[c as usize].symbol == symbol)?;
            [0, 2, 8][tag as usize - 10]
        }
        // (a name written alone, of a fn no overload shared in the writer's build, that is one in this build's: which
        // member it was is not known, and the fn is compiled again)
        _ if overloaded(prog, id) => return None,
        _ => tag,
    };
    if tag == 0 {
        return Some(id);
    }
    let na = r.u8()? as usize;
    let mut args = Vec::with_capacity(na);
    let mut insts = insts.lock().unwrap();
    for _ in 0..na {
        // Repeated calls and vtable entries often share the same concrete
        // argument. Keep the decoder's validation and reuse name resolution.
        // (one read before is known by its bytes alone: the ones kept were read whole, and none is another's start)
        let start = r.pos;
        // (a primitive's one byte, below 18, is read as it is)
        let known = r.d.get(start).filter(|&&tag| tag >= 18).and_then(|_| crate::types_enc::ty_end(r.d, start))
            .and_then(|end| Some((end, *insts.decoded_args.get(&r.d[start..end])?)));
        let ty = if let Some((end, t)) = known {
            r.pos = end;
            t
        } else {
            match crate::types_enc::read_ty(r.d, &mut r.pos)? {
                crate::types::TySyn::Prim(t) => t,
                ts => {
                    let t = prog.resolve_with(&ts, &|n| prog.placeholder_named(n)).ok()?;
                    insts.decoded_args.insert(r.d[start..r.pos].to_vec(), t);
                    t
                }
            }
        };
        args.push(ty);
    }
    let target = insts.request(prog, id, args).ok()?;
    Some(if tag == 8 { insts.request_once(prog, target) } else { target })
}

/// encode_blob's first number: the bit that says the anonymous data's fn pointers are written (above any alignment)
const DATA_SYMS: u32 = 34;

/// Writes the machine code + relocations + anonymous data + vtables + panic locations (integers as varints, offsets and lines as deltas from the previous one)
pub fn encode_blob(b: &Blob, prog: &Program, insts: &Insts, out: &mut Vec<u8>) {
    encode_blob_with(b, prog, out, |w, id| put_func(w, id, prog, insts))
}

/// Only for a snapshot containing the exact instance table.
pub fn encode_local_blob(b: &Blob, prog: &Program, out: &mut Vec<u8>) {
    encode_blob_with(b, prog, out, |w, id| {
        w.push(0);
        put_uv(w, id as u64);
    })
}

fn encode_blob_with(b: &Blob, prog: &Program, out: &mut Vec<u8>, put: impl Fn(&mut Vec<u8>, u32)) {
    // (the low bit: the closures' facts follow at the end; the next: the pointers in the anonymous data follow it;
    // DATA_SYMS, above the alignment: the fns, statics and vtables the anonymous data points to follow those)
    put_uv(out, (!b.data_syms.is_empty() as u64) << DATA_SYMS | (b.align as u64) << 2 | (!b.data_relocs.is_empty() as u64) << 1 | !b.clo_facts.is_empty() as u64);
    put_bytes(out, &b.code);
    put_uv(out, b.relocs.len() as u64);
    let mut prev = 0u32;
    for r in &b.relocs {
        put_sv(out, r.offset as i64 - prev as i64);
        prev = r.offset;
        out.push(r.kind);
        put_sv(out, r.addend);
        match &r.target {
            Target::Func(id) => put(out, *id),
            Target::SelfOffset(o) => {
                out.push(1);
                put_uv(out, *o as u64);
            }
            Target::Data(k) => {
                out.push(3);
                put_uv(out, *k as u64);
            }
            // A static by name (its number changes with the order of the items)
            Target::Static(ci) => {
                out.push(4);
                put_name(out, &prog.consts[*ci as usize].name);
            }
            Target::Vtable(k) => {
                out.push(5);
                put_uv(out, *k as u64);
            }
            Target::Sym(n) => {
                out.push(7);
                put_bytes(out, n.as_bytes());
            }
        }
    }
    put_uv(out, b.datas.len() as u64);
    for d in &b.datas {
        put_bytes(out, d);
    }
    if !b.data_relocs.is_empty() {
        put_uv(out, b.data_relocs.len() as u64);
        for &(d, o, t) in &b.data_relocs {
            put_uv(out, d as u64);
            put_uv(out, o as u64);
            put_uv(out, t as u64);
        }
    }
    if !b.data_syms.is_empty() {
        put_uv(out, b.data_syms.len() as u64);
        for &(d, o, t) in &b.data_syms {
            put_uv(out, d as u64);
            put_uv(out, o as u64);
            // (tagged as a relocation's target is)
            match t {
                DataSym::Func(f) => put(out, f),
                DataSym::Static(ci, addend) => {
                    out.push(if addend == 0 { 4 } else { 9 });
                    put_name(out, &prog.consts[ci as usize].name);
                    if addend != 0 {
                        put_uv(out, addend as u64);
                    }
                }
                DataSym::Vtable(k) => {
                    out.push(5);
                    put_uv(out, k as u64);
                }
            }
        }
    }
    put_uv(out, b.vtables.len() as u64);
    for vt in &b.vtables {
        put_uv(out, vt.len() as u64);
        for &f in vt {
            put(out, f);
        }
    }
    put_uv(out, b.traps.len() as u64);
    let (mut po, mut pl) = (0i64, 0i64);
    for &(o, info, m) in &b.traps {
        let (kind, line, col) = (info >> 27, (info >> 11) & 0xFFFF, info & 0x7FF);
        put_sv(out, o as i64 - po);
        po = o as i64;
        let m1 = if m == u32::MAX { 0 } else { m as u64 + 1 };
        put_uv(out, kind as u64 | (m1 << 4));
        put_sv(out, line as i64 - pl);
        pl = line as i64;
        put_uv(out, col as u64);
    }
    // (0: neither; else the base and 1 bit: whether it is Blob::trap_base)
    put_uv(out, match (b.line_base, b.trap_base) {
        (Some(l), _) => (l as u64 + 1) << 1,
        (None, Some(l)) => ((l as u64 + 1) << 1) | 1,
        (None, None) => 0,
    });
    // (what the lowering told the closures it makes: by the body's name)
    if b.clo_facts.is_empty() {
        return;
    }
    put_uv(out, b.clo_facts.len() as u64);
    for f in &b.clo_facts {
        put_bytes(out, prog.names[f.body as usize].as_bytes());
        out.push(f.kind_free as u8 | (f.rg.is_some() as u8) << 1 | (f.once as u8) << 2 | ((!f.param_bounds.is_empty()) as u8) << 3 | (f.want.is_some() as u8) << 4 | (f.path_callback as u8) << 5
            | ((!f.path_captures.is_empty()) as u8) << 6 | (f.bound_calls.is_some() as u8) << 7);
        if !f.path_captures.is_empty() {
            put_uv(out, f.path_captures.len() as u64);
            for name in &f.path_captures {
                put_bytes(out, name.as_bytes());
            }
        }
        if let Some(w) = f.want {
            out.push((w == "FnMut") as u8 | (f.made as u8) << 1);
        }
        if let Some(rg) = &f.rg {
            put_uv(out, rg.codes.len() as u64);
            for c in &rg.codes {
                put_bytes(out, c);
            }
            put_uv(out, rg.caps.len() as u64);
            for c in &rg.caps {
                match c {
                    Some(c) => {
                        out.push(1);
                        put_bytes(out, c);
                    }
                    None => out.push(0),
                }
            }
            put_uv(out, rg.known.len() as u64);
            for &(l, s) in &rg.known {
                out.extend_from_slice(&[l, s]);
            }
            put_uv(out, rg.open.len() as u64);
            for &(l, s) in &rg.open {
                out.extend_from_slice(&[l, s]);
            }
            put_uv(out, rg.lts.len() as u64);
            for (n, c) in &rg.lts {
                put_bytes(out, n.as_bytes());
                out.push(*c);
            }
        }
        if !f.param_bounds.is_empty() {
            put_uv(out, f.param_bounds.len() as u64);
            for &(input, parameter) in &f.param_bounds {
                out.extend_from_slice(&[input, parameter]);
            }
        }
        if let Some(calls) = &f.bound_calls {
            out.extend_from_slice(&calls.0.to_le_bytes());
            put_uv(out, calls.1.len() as u64);
            for (at, e, call) in &calls.1 {
                put_uv(out, at.line as u64);
                put_uv(out, at.col as u64);
                out.extend_from_slice(&e.to_le_bytes());
                // (no trait's name: a call of no bound's method)
                let Some(call) = call else {
                    put_bytes(out, b"");
                    continue;
                };
                put_bytes(out, call.tr.as_bytes());
                out.extend_from_slice(&[call.steps, call.pointer as u8 | (call.bound.is_some() as u8) << 1]);
                if let Some(bound) = &call.bound {
                    put_bytes(out, bound.as_bytes());
                }
            }
        }
    }
}

fn get_clo_fact(r: &mut Rd, prog: &Program) -> Option<CloFact> {
    let body = *prog.index.get(get_name(r)?)?;
    let fl = r.u8()?;
    let mut path_captures = Vec::new();
    if fl & 64 != 0 {
        for _ in 0..r.uv()? {
            path_captures.push(get_name(r)?.to_string());
        }
    }
    let w = if fl & 16 != 0 { r.u8()? } else { 0 };
    let want = (fl & 16 != 0).then_some(if w & 1 == 0 { "Fn" } else { "FnMut" });
    let rg = if fl & 2 != 0 {
        let mut rg = CloRg::default();
        for _ in 0..r.uv()? {
            let n = r.uv()? as usize;
            rg.codes.push(r.take(n)?.to_vec());
        }
        for _ in 0..r.uv()? {
            rg.caps.push(match r.u8()? {
                0 => None,
                _ => {
                    let n = r.uv()? as usize;
                    Some(r.take(n)?.to_vec())
                }
            });
        }
        for _ in 0..r.uv()? {
            rg.known.push((r.u8()?, r.u8()?));
        }
        for _ in 0..r.uv()? {
            rg.open.push((r.u8()?, r.u8()?));
        }
        for _ in 0..r.uv()? {
            let n = get_name(r)?.to_string();
            rg.lts.push((n, r.u8()?));
        }
        Some(Box::new(rg))
    } else {
        None
    };
    let mut param_bounds = Vec::new();
    if fl & 8 != 0 {
        for _ in 0..r.uv()? {
            param_bounds.push((r.u8()?, r.u8()?));
        }
    }
    let bound_calls = if fl & 128 != 0 {
        let hash = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
        let mut calls = Vec::new();
        for _ in 0..r.uv()? {
            let at = crate::parse::Pos { line: r.uv()? as u32, col: r.uv()? as u32 };
            let e = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
            let tr = get_name(r)?.to_string();
            if tr.is_empty() {
                calls.push((at, e, None));
                continue;
            }
            let (steps, flags) = (r.u8()?, r.u8()?);
            let bound = if flags & 2 != 0 { Some(get_name(r)?.to_string()) } else { None };
            calls.push((at, e, Some(crate::program::BoundCall { tr, bound, steps, pointer: flags & 1 != 0 })));
        }
        Some(crate::program::ClosureCalls::new((hash, calls)))
    } else {
        None
    };
    Some(CloFact { bound_calls, body, path_captures, path_callback: fl & 32 != 0, kind_free: fl & 1 != 0, once: fl & 4 != 0, rg, param_bounds, want, made: w & 2 != 0 })
}

/// The inverse of encode_blob. Callee instances are requested again from insts
pub fn decode_blob(d: &[u8], prog: &Program, insts: &Mutex<Insts>) -> Option<Blob> {
    decode_blob_with(d, prog, insts, |r, tag| get_func(r, tag, prog, insts))
}

pub fn decode_local_blob(d: &[u8], prog: &Program, insts: &Mutex<Insts>) -> Option<Blob> {
    decode_blob_with(d, prog, insts, |r, tag| {
        (tag == 0).then_some(())?;
        u32::try_from(r.uv()?).ok()
    })
}

fn decode_blob_with(d: &[u8], prog: &Program, insts: &Mutex<Insts>, get: impl Fn(&mut Rd, u8) -> Option<u32>) -> Option<Blob> {
    let mut r = Rd { d, pos: 0 };
    let a0 = r.uv()?;
    let align = (a0 >> 2) as u32;
    let n = r.uv()? as usize;
    let code = r.take(n)?.to_vec();
    let nr = r.uv()? as usize;
    let mut relocs = Vec::with_capacity(nr);
    let mut prev = 0i64;
    for _ in 0..nr {
        prev += r.sv()?;
        let offset = prev as u32;
        let kind = r.u8()?;
        crate::acg::elf_reloc_kind(kind)?;
        let addend = r.sv()?;
        let tag = r.u8()?;
        let target = match tag {
            0 | 2 | 6 | 8 | 10 | 11 | 12 => Target::Func(get(&mut r, tag)?),
            1 => Target::SelfOffset(r.uv()? as u32),
            3 => Target::Data(r.uv()? as u32),
            4 => Target::Static(*prog.const_index.get(get_name(&mut r)?)?),
            5 => Target::Vtable(r.uv()? as u32),
            7 => Target::Sym(get_name(&mut r)?.to_string()),
            _ => return None,
        };
        relocs.push(BlobReloc { offset, kind, addend, target });
    }
    let nd = r.uv()? as usize;
    let mut datas = Vec::with_capacity(nd);
    for _ in 0..nd {
        let n = r.uv()? as usize;
        datas.push(r.take(n)?.to_vec());
    }
    let ndr = if a0 & 2 != 0 { r.uv()? as usize } else { 0 };
    let mut data_relocs = Vec::with_capacity(ndr);
    for _ in 0..ndr {
        data_relocs.push((r.uv()? as u32, r.uv()? as u32, r.uv()? as u32));
    }
    let nds = if a0 >> DATA_SYMS & 1 != 0 { r.uv()? as usize } else { 0 };
    // (most blobs have none: no call for an empty one's capacity)
    let mut data_syms = Vec::new();
    if nds > 0 {
        data_syms.reserve_exact(nds);
    }
    for _ in 0..nds {
        let (d, o) = (r.uv()? as u32, r.uv()? as u32);
        let tag = r.u8()?;
        let t = match tag {
            4 => DataSym::Static(*prog.const_index.get(get_name(&mut r)?)?, 0),
            9 => DataSym::Static(*prog.const_index.get(get_name(&mut r)?)?, r.uv()? as u32),
            5 => DataSym::Vtable(r.uv()? as u32),
            _ => DataSym::Func(get(&mut r, tag)?),
        };
        data_syms.push((d, o, t));
    }
    let nv = r.uv()? as usize;
    let mut vtables = Vec::with_capacity(nv);
    for _ in 0..nv {
        let n = r.uv()? as usize;
        let mut vt = Vec::with_capacity(n);
        for _ in 0..n {
            let tag = r.u8()?;
            vt.push(get(&mut r, tag)?);
        }
        vtables.push(vt);
    }
    let nt = r.uv()? as usize;
    let mut traps = Vec::with_capacity(nt);
    let (mut po, mut pl) = (0i64, 0i64);
    for _ in 0..nt {
        po += r.sv()?;
        let km = r.uv()?;
        pl += r.sv()?;
        let col = r.uv()? as u32;
        let info = ((km & 0xF) as u32) << 27 | ((pl as u32) & 0xFFFF) << 11 | (col & 0x7FF);
        let m = (km >> 4) as u32;
        traps.push((po as u32, info, m.wrapping_sub(1)));
    }
    let (line_base, trap_base) = match r.uv()? {
        0 => (None, None),
        v if v & 1 == 0 => (Some((v >> 1) as u32 - 1), None),
        v => (None, Some((v >> 1) as u32 - 1)),
    };
    // (the closures' facts go back to insts: their bodies are checked as the lowering, not made here, told them)
    let nf = if a0 & 1 != 0 { r.uv()? as usize } else { 0 };
    let mut clo_facts = Vec::with_capacity(nf);
    for _ in 0..nf {
        clo_facts.push(get_clo_fact(&mut r, prog)?);
    }
    if !clo_facts.is_empty() {
        let mut g = insts.lock().unwrap();
        g.give_facts(&clo_facts);
    }
    Some(Blob { align, code, relocs, datas, data_relocs, data_syms, vtables, traps, line_base, trap_base, code_ref: None, clo_facts })
}

#[cfg(test)]
mod save_tests {
    use super::{BuildCache, FxMap, Key, PACKED, Rd, compare_payloads, put_uv, unpack};

    #[test]
    fn runtime_names_and_literal_names_round_trip() {
        use super::{Rd, get_name, put_bytes, put_name, short_name};
        for code in 128..=255 {
            let Some(name) = short_name(code) else { continue };
            let mut encoded = vec![];
            put_name(&mut encoded, name);
            assert_eq!(encoded, [1, code]);
            assert_eq!(get_name(&mut Rd { d: &encoded, pos: 0 }), Some(name));
        }
        for name in ["", "x", "π", "String::push", "other::push", "__exr_user_fn"] {
            let mut literal = vec![];
            put_bytes(&mut literal, name.as_bytes());
            assert_eq!(get_name(&mut Rd { d: &literal, pos: 0 }), Some(name));
            let mut encoded = vec![];
            put_name(&mut encoded, name);
            assert_eq!(get_name(&mut Rd { d: &encoded, pos: 0 }), Some(name));
        }
        assert_eq!(get_name(&mut Rd { d: &[1, 255], pos: 0 }), None);
    }

    /// save writes through a tmp file of this process's own and leaves none behind; open reads back what was saved.
    /// (Two processes saving at once each rename their own complete file: formal/tla/CacheSave.tla)
    #[test]
    fn compact_entries_survive_edits_and_partial_writes() {
        let dir = std::env::temp_dir().join(format!("build_cache_compact_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.cache");
        // Equal entries, a single trailing difference after a long gap,
        // some multi-byte changes and a pair without any equal bytes.
        let mut values: Vec<_> = (0..300u16).map(|i| {
            let mut b = vec![0; 1024];
            b[10..12].copy_from_slice(&i.to_le_bytes());
            b[900..904].copy_from_slice(&(i as u32 * 1234567).to_le_bytes());
            b[1023] = i as u8;
            b
        }).collect();
        values.extend([vec![], vec![], vec![42], vec![42], vec![2; 4096], vec![3; 4096]]);
        let mut entries: Vec<_> = values.iter().enumerate().map(|(k, v)| (k as Key, v.as_slice())).collect();
        BuildCache::save_compact(&path, &mut entries).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.starts_with(PACKED));
        let disk = BuildCache::open(&path);
        assert!(disk.append_budget() > 0);
        for (k, v) in &entries {
            assert_eq!(disk.get(*k), Some(*v));
        }
        BuildCache::append(&path, &[(0, b"edited"), (400, b"new")]).unwrap();
        let disk = BuildCache::open(&path);
        assert_eq!(disk.get(0), Some(b"edited".as_slice()));
        assert_eq!(disk.get(400), Some(b"new".as_slice()));
        let mut cut = std::fs::read(&path).unwrap();
        cut.pop();
        std::fs::write(&path, &cut).unwrap();
        let disk = BuildCache::open(&path);
        assert_eq!(disk.get(0), Some(values[0].as_slice()));
        assert_eq!(disk.get(400), None);
        assert_eq!(disk.append_budget(), 0);
        for end in [8, 17, raw.len() / 2, raw.len() - 1] {
            std::fs::write(&path, &raw[..end]).unwrap();
            assert_eq!(BuildCache::open(&path).len(), 0);
        }
        for i in [8, 15, 20, raw.len() - 18, raw.len() - 1] {
            let mut bad = raw.clone();
            bad[i] ^= 0x80;
            std::fs::write(&path, bad).unwrap();
            assert_eq!(BuildCache::open(&path).len(), 0);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn payload_order_matches_length_then_bytes() {
        for len in [0, 1, 15, 16, 17, 31, 32, 33, 128, 319] {
            let a = vec![127; len];
            let mut b = a.clone();
            assert!(compare_payloads(&a, &b).is_eq());
            for i in 0..len {
                b[i] = if i % 2 == 0 { 0 } else { 255 };
                assert_eq!(compare_payloads(&a, &b), a.cmp(&b));
                b[i] = a[i];
            }
            b.push(0);
            b[0] = 0;
            assert!(compare_payloads(&a, &b).is_lt());
            assert!(compare_payloads(&b, &a).is_gt());
        }
    }

    #[test]
    fn compact_interleaved_code_families() {
        let values: Vec<_> = (0..64u8).map(|i| {
            let mut code = vec![i % 4; 512];
            code[510] = i;
            code
        }).collect();
        let mut entries: Vec<_> = values.iter().enumerate().map(|(i, v)| (i as Key, v.as_slice())).collect();
        let size = values.len() * 512;
        let bytes = super::pack(&mut entries, size);
        assert!(bytes.len() < size / 8);
        let mut index = FxMap::default();
        let data = unpack(&mut Rd { d: &bytes, pos: PACKED.len() }, &mut index).unwrap();
        for (i, value) in values.iter().enumerate() {
            let (a, b) = index[&(i as u64)];
            assert_eq!(&data[a..b], value);
        }
    }

    #[test]
    fn adjacent_short_and_long_integers() {
        let values = [0, 127, 128, 1, 16383, 16384, u64::MAX, 0];
        let mut d = Vec::new();
        for value in values {
            put_uv(&mut d, value);
        }
        let mut rd = Rd { d: &d, pos: 0 };
        for value in values {
            assert_eq!(rd.uv(), Some(value));
        }
        assert_eq!(rd.pos, d.len());
        assert_eq!(rd.uv(), None);
        for len in 1..=11 {
            let mut truncated = Rd { d: &[0x80; 11][..len], pos: 0 };
            assert_eq!(truncated.uv(), None);
        }
    }

    #[test]
    fn compact_bad_lengths_are_cache_misses() {
        let mut rd = Rd { d: &[5], pos: 1 };
        assert!(rd.take(usize::MAX).is_none());
        let mut data = PACKED.to_vec();
        data.extend_from_slice(&16u64.to_le_bytes());
        put_uv(&mut data, 2);
        put_uv(&mut data, 8);
        put_uv(&mut data, 2);
        data.extend_from_slice(&[0; 24]); // first key and value, second key
        data.extend_from_slice(&[2, 63]);
        put_uv(&mut data, u64::MAX);
        let key = crate::key::text_key(&data);
        data.extend_from_slice(&key.to_le_bytes());
        assert!(unpack(&mut Rd { d: &data, pos: 8 }, &mut FxMap::default()).is_none());
    }

    #[test]
    fn save_then_open() {
        let dir = std::env::temp_dir().join(format!("build_cache_save_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.cache");
        // (a tmp file of the name every process used before: it is not ours, and is left alone)
        std::fs::write(dir.join("p.cache.tmp"), b"partial").unwrap();
        BuildCache::save(&path, &[(1, b"one".as_slice()), (2, b"two".as_slice())]).unwrap();
        let c = BuildCache::open(&path);
        assert_eq!(c.get(1), Some(b"one".as_slice()));
        assert_eq!(c.get(2), Some(b"two".as_slice()));
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["p.cache", "p.cache.tmp"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
