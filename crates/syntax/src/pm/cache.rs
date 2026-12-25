//! The previous successful expansion of one local crate. The caller's key
//! covers the compiler, cfg, dependencies and macro builds, but not local
//! source edits. Each entry stores offsets relative to its own invocation.
use super::{Expansion, InputSpan, Kind, Lib, worker::Backend};
use crate::enc::{Enc, Rd};
use crate::fxhash::FxMap;
use crate::key::{Key, KeyHasher, text_key};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Entries = FxMap<Key, VecDeque<Expansion>>;

#[derive(Debug, Default)]
struct Data {
    previous: Entries,
    next: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ItemCache(Arc<Mutex<Data>>);

impl ItemCache {
    /// Attach only to the Lib copies used by this crate. The worker itself
    /// may be shared by several crates in the same build.
    pub fn load(libs: &mut [Lib], path: &std::path::Path, context: &str) -> Self {
        let previous = std::fs::read(path).ok().and_then(|bytes| decode(&bytes)).unwrap_or_default();
        let cache = Self(Arc::new(Mutex::new(Data { previous, next: Vec::new() })));
        for lib in libs {
            let mut key = KeyHasher::new();
            key.add(context);
            key.add(&lib.name);
            match &lib.backend {
                Backend::Dylib(path) => key.add(path),
                Backend::Worker { worker, .. } => {
                    key.add("worker");
                    key.add(&worker.lock().unwrap_or_else(|e| e.into_inner()).path);
                }
            }
            lib.cache = Some((key.finish(), cache.clone()));
        }
        cache
    }

    pub fn save(self, path: PathBuf) {
        let mut data = self.0.lock().unwrap();
        // One generation, including hits, so deleted inputs do not accumulate.
        if data.next.is_empty() && data.previous.is_empty() { return; }
        let digest = text_key(&data.next);
        data.next.extend_from_slice(&digest.to_le_bytes());
        let suffix = format!("pm-items.{}.tmp", std::process::id());
        let tmp = path.with_extension(suffix.as_str());
        let _ = crate::fsw::replace(tmp, path, &data.next);
    }

    pub(super) fn invocation(lib: &Lib, kind: Kind, name: &str, attr: Option<&str>, body: &str, env: &[(String, String)]) -> Option<(Self, Key)> {
        let (library, cache) = lib.cache.as_ref()?;
        if let Backend::Worker { worker, .. } = &lib.backend
            && worker.lock().unwrap_or_else(|e| e.into_inner()).dylib.is_some()
        {
            return None;
        }
        let mut key = KeyHasher::new();
        key.add(&(library, kind, name, attr, body, env));
        Some((cache.clone(), key.finish()))
    }

    pub(super) fn take(&self, key: Key) -> Option<Expansion> {
        // Repeated identical calls are distinct. Never reuse a result from
        // an earlier invocation in the current expansion.
        self.0.lock().unwrap().previous.get_mut(&key)?.pop_front()
    }

    pub(super) fn record(&self, key: Key, out: &Expansion) {
        let mut data = self.0.lock().unwrap();
        let buf = &mut data.next;
        buf.extend_from_slice(&key.to_le_bytes());
        out.text.enc(buf);
        (out.spans.len() as u64).enc(buf);
        for (offset, span) in &out.spans {
            (*offset as u64).enc(buf);
            span.attribute.enc(buf);
            (span.range.start as u64).enc(buf);
            (span.range.end as u64).enc(buf);
        }
    }
}

fn decode(bytes: &[u8]) -> Option<Entries> {
    let (body, digest) = bytes.split_at(bytes.len().checked_sub(16)?);
    if digest != text_key(body).to_le_bytes() { return None; }
    let mut entries = Entries::default();
    let mut r = Rd::new(body);
    while r.pos < body.len() {
        let id: [u8; 16] = r.take(16)?.try_into().ok()?;
        let key = Key::from_le_bytes(id);
        let text = String::dec(&mut r)?;
        let mut spans = Vec::new();
        for _ in 0..r.varint()? {
            let offset = r.varint()? as usize;
            let attribute = bool::dec(&mut r)?;
            let range = r.varint()? as usize..r.varint()? as usize;
            if offset > text.len() || range.start > range.end { return None; }
            spans.push((offset, InputSpan { attribute, range }));
        }
        entries.entry(key).or_default().push_back(Expansion { text, spans });
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_requires_the_same_inputs_and_consumes_duplicate_calls_in_order() {
        let path = std::env::temp_dir().join(format!("zust-pm-{}.pm-items", std::process::id()));
        let mut libs = [super::super::dylib_lib("pm", std::path::Path::new("libpm.so"), vec![])];
        let _ = std::fs::remove_file(&path);
        let env = [("NAME".to_string(), "one".to_string())];
        let key = |lib: &Lib, attr, env| ItemCache::invocation(lib, Kind::Attr, "a", Some(attr), "struct S;", env).unwrap().1;
        let cache = ItemCache::load(&mut libs, &path, "first");
        let id = key(&libs[0], "x", &env);
        for s in ["first", "second"] {
            cache.record(id, &Expansion::from(s.to_string()));
            assert!(cache.take(id).is_none());
        }
        cache.save(path.clone());

        let cache = ItemCache::load(&mut libs, &path, "first");
        assert!(cache.take(key(&libs[0], "y", &env)).is_none());
        assert!(cache.take(key(&libs[0], "x", &[])).is_none());
        assert_eq!(cache.take(id).unwrap().text, "first");
        assert_eq!(cache.take(id).unwrap().text, "second");
        assert!(cache.take(id).is_none());
        let cache = ItemCache::load(&mut libs, &path, "rebuilt");
        assert!(cache.take(key(&libs[0], "x", &env)).is_none());
        let mut bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        bytes[0] ^= 1;
        assert!(decode(&bytes).is_none());
        assert!(decode(&bytes[..8]).is_none());
    }
}
