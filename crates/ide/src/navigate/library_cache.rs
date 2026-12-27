//! On-disk indexes without live tokens or editor state. Workspace files
//! also keep their cfg and reload data, separate from public libraries.
//! The caller assigns the current crate number on each load.
use super::{Arc, Def, FileIndex, FxMap, IndexSource, Retained, SymKind};
use std::path::{Path, PathBuf};
use zust_syntax::key::{Key, KeyHasher, text_key};
use zust_syntax::penc::{PEnc, PRd};

const MAX: usize = 4 * 1024 * 1024;

fn stamp(text: Key, module: &[String], data: &[u8]) -> Key {
    let mut key = KeyHasher::new();
    // Bump when library indexing or the layout changes.
    key.add("library index 3");
    key.add(&text);
    key.add(module);
    key.add(&text_key(data));
    key.finish()
}

/// A cache of definition-only indexes for the sysroot and registry.
/// Each path gets one slot even when its contents change in place.
pub struct LibraryCache {
    dir: Option<PathBuf>,
    bundled: FxMap<Key, &'static [u8]>,
}

impl LibraryCache {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir: dir.filter(|p| p.is_absolute() && std::fs::create_dir_all(p).is_ok()),
            bundled: FxMap::default(),
        }
    }

    /// Append an immutable library index to a build-time bundle. It
    /// contains no source text, absolute paths, or stable crate numbers.
    pub fn bundle(out: &mut Vec<u8>, text: String, module: Vec<String>) {
        let key = Self::key(&text, &module);
        let mut b = vec![];
        FileIndex::library(text, module).save_library(&mut b);
        if b.len() <= MAX {
            out.extend_from_slice(&key.to_le_bytes());
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            out.extend_from_slice(&b);
        }
    }

    fn key(text: impl AsRef<[u8]>, module: &[String]) -> Key {
        let mut key = KeyHasher::new();
        key.add(module);
        key.add(&text_key(text.as_ref()));
        key.finish()
    }

    /// Try bundled records only when the module path and the full
    /// contents of the installed rust-src file still match.
    pub fn with_bundle(mut self, data: &'static [u8]) -> Self {
        let mut r = PRd::new(data);
        while let (Some(key), Some(len)) = (r.take(16), r.take(4)) {
            let n = u32::from_le_bytes(len.try_into().unwrap()) as usize;
            let Some(body) = r.take(n) else { break };
            self.bundled.insert(Key::from_le_bytes(key.try_into().unwrap()), body);
        }
        self
    }

    pub fn index(&self, path: &Path, text: String, module: Vec<String>) -> FileIndex {
        self.index_bytes(path, text.into_bytes(), module).expect("valid library source")
    }

    /// Cache hits use only the source digest. Validate UTF-8 when
    /// indexing new bytes, without scanning unchanged library text twice.
    pub fn index_bytes(&self, path: &Path, text: Vec<u8>, module: Vec<String>) -> Option<FileIndex> {
        if !self.bundled.is_empty() && let Some(b) = self.bundled.get(&Self::key(&text, &module))
            && let Some(index) = FileIndex::load_library(b, &module)
        {
            return Some(index);
        }
        let Some(root) = &self.dir else {
            return Some(FileIndex::library(String::from_utf8(text).ok()?, module));
        };
        let k = text_key(path.as_os_str().as_encoded_bytes());
        let file = root.join(format!("{k:032x}"));
        if let Some(index) = Self::read(&file, &text, &module) {
            return Some(index);
        }
        let src = text_key(&text);
        let index = FileIndex::library(String::from_utf8(text).ok()?, module);
        let mut b = vec![0; 16];
        index.save_library(&mut b);
        Self::write(&file, src, &index.module, b);
        Some(index)
    }

    fn write(file: &Path, src: Key, module: &[String], mut b: Vec<u8>) {
        if b.len() <= MAX {
            let hash = stamp(src, module, &b[16..]);
            b[..16].copy_from_slice(&hash.to_le_bytes());
            let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
            let _ = zust_syntax::fsw::replace(tmp, file, b);
        }
    }

    fn read(file: &Path, text: impl AsRef<[u8]>, module: &[String]) -> Option<FileIndex> {
        let data = Self::data(file, || text_key(text.as_ref()), module)?;
        FileIndex::load_library(&data[16..], module)
    }

    fn data(file: &Path, src: impl FnOnce() -> Key, module: &[String]) -> Option<Vec<u8>> {
        use std::io::Read;
        let f = std::fs::File::open(file).ok()?;
        let size = usize::try_from(f.metadata().ok()?.len()).ok()?;
        if !(16..=MAX).contains(&size) {
            return None;
        }
        let mut data = Vec::with_capacity(size);
        f.take(size as u64).read_to_end(&mut data).ok()?;
        let (sig, body) = data.split_at_checked(16)?;
        if sig != stamp(src(), module, body).to_le_bytes() {
            return None;
        }
        Some(data)
    }
}

/// Indexes of closed workspace files that would otherwise need to be
/// tokenized and immediately discarded when the editor starts.
pub struct WorkspaceCache(PathBuf);

/// Out-of-line module declarations and literal include paths. Their
/// resolution still depends on the current file hierarchy and build.
pub type Layout = (Vec<(Vec<String>, String, Option<String>)>, Vec<(bool, String)>);

impl WorkspaceCache {
    pub fn new(dir: PathBuf) -> Option<Self> {
        if !dir.is_absolute() {
            return None;
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).ok()?;
        Some(Self(dir))
    }

    /// Discovering modules comes before the workspace index. Cache only
    /// syntax here so a change of features, crate or directory cannot
    /// cause a stale path or module assignment.
    pub fn layout(&self, path: &Path, source: &mut IndexSource, scan: impl FnOnce(&mut IndexSource) -> Layout) -> Layout {
        let slot = text_key(path.as_os_str().as_encoded_bytes());
        let file = self.0.join(format!("modules-{slot:032x}"));
        let mut key = KeyHasher::new();
        key.add("module syntax 1");
        key.add(&text_key(source.text().as_bytes()));
        let key = key.finish();
        if let Some(data) = LibraryCache::data(&file, || key, &[]) {
            let r = &mut PRd::new(&data[16..]);
            if let Some(result) = Layout::pdec(r) && r.at_end() {
                return result;
            }
        }
        let result = scan(source);
        let mut data = vec![0; 16];
        result.penc(&mut data);
        LibraryCache::write(&file, key, &[], data);
        result
    }

    pub fn index(&self, path: &Path, source: IndexSource, module: Vec<String>, features: Option<Vec<String>>) -> FileIndex {
        let slot = text_key(path.as_os_str().as_encoded_bytes());
        let file = self.0.join(format!("{slot:032x}"));
        let text = text_key(source.text().as_bytes());
        let mut key = KeyHasher::new();
        // cfg_pred uses the analyzer host as well as Cargo features.
        key.add("workspace index 1");
        key.add(&(std::env::consts::OS, std::env::consts::FAMILY, std::env::consts::ARCH, usize::BITS));
        key.add(&(cfg!(target_endian = "little"), cfg!(target_env = "gnu"), cfg!(target_env = "msvc"),
            cfg!(target_env = "musl"), cfg!(target_vendor = "apple"), cfg!(target_vendor = "pc")));
        key.add(&text);
        key.add(&features);
        let key = key.finish();
        if let Some(data) = LibraryCache::data(&file, || key, &module)
            && let Some(mut index) = FileIndex::load_workspace(&data[16..], &module, text)
        {
            index.features = features;
            return index;
        }
        let index = FileIndex::workspace(source, module, features, true);
        let mut data = vec![0; 16];
        index.save_workspace(&mut data);
        LibraryCache::write(&file, key, &index.module, data);
        index
    }
}

impl FileIndex {
    fn save_library(&self, w: &mut Vec<u8>) {
        self.defs.len().penc(w);
        let (mut module, mut container): (&[String], &str) = (&self.module, "");
        for d in &self.defs {
            d.name.penc(w);
            (d.kind as u8).penc(w);
            d.owner.penc(w);
            let change = (module != &*d.module) as u8 | (((container != &*d.container) as u8) << 1);
            w.push(change);
            if change & 1 != 0 {
                module = &d.module;
                module.len().penc(w);
                for m in module {
                    m.penc(w);
                }
            }
            if change & 2 != 0 {
                container = &d.container;
                container.len().penc(w);
                w.extend_from_slice(container.as_bytes());
            }
            d.start.penc(w);
            d.end.penc(w);
            d.item_start.penc(w);
            d.item_end.penc(w);
            d.ty.penc(w);
            d.params.penc(w);
            d.fnret.penc(w);
            d.has_self.penc(w);
            for n in d.pos {
                w.extend_from_slice(&n.to_le_bytes());
            }
        }
        self.uses.penc(w);
        self.use_syms.penc(w);
        self.impls.penc(w);
        self.derives.penc(w);
    }

    fn save_workspace(&self, w: &mut Vec<u8>) {
        self.save_library(w);
        let saved = self.retained.as_ref().unwrap();
        saved.use_at.penc(w);
        saved.cfg_sites.penc(w);
        saved.macros.penc(w);
        self.inactive.penc(w);
        // Hashes do not compress as varints.
        self.names.len().penc(w);
        for n in &self.names {
            w.extend_from_slice(&n.to_le_bytes());
        }
    }

    fn load_workspace(bytes: &[u8], path: &[String], key: Key) -> Option<Self> {
        let r = &mut PRd::new(bytes);
        let mut f = Self::load_symbols(r, path, bytes.len())?;
        f.lib = false;
        f.retained = Some(Box::new(Retained {
            key,
            use_at: Vec::pdec(r)?,
            cfg_sites: Vec::pdec(r)?,
            macros: Vec::pdec(r)?,
        }));
        f.inactive = Vec::pdec(r)?;
        let n = r.len()?;
        let names = r.take(n.checked_mul(8)?)?;
        if !r.at_end() {
            return None;
        }
        f.names = names.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
        Some(f)
    }

    fn load_library(bytes: &[u8], path: &[String]) -> Option<Self> {
        let r = &mut PRd::new(bytes);
        let f = Self::load_symbols(r, path, bytes.len())?;
        r.at_end().then_some(f)
    }

    fn load_symbols(r: &mut PRd<'_>, path: &[String], size: usize) -> Option<Self> {
        use SymKind::*;
        const KINDS: &[SymKind] = &[
            Module, Struct, Enum, Union, Trait, Impl, Function, Method, Const, Static, TypeAlias,
            Field, Variant, Macro, Extern,
        ];
        let n = r.len()?;
        if n > size / 16 {
            return None;
        }
        let mut defs = Vec::with_capacity(n);
        let mut container: Arc<str> = Arc::from("");
        let mut module: Arc<[String]> = Arc::from(path);
        for _ in 0..n {
            let name = String::pdec(r)?;
            let kind = *KINDS.get(r.u8()? as usize)?;
            let owner = String::pdec(r)?;
            let change = r.u8()?;
            if change & 1 != 0 {
                module = Arc::from(Vec::<String>::pdec(r)?);
            }
            if change & 2 != 0 {
                container = Arc::from(String::pdec(r)?);
            }
            defs.push(Def {
                name,
                kind,
                owner,
                module: module.clone(),
                container: container.clone(),
                start: usize::pdec(r)?,
                end: usize::pdec(r)?,
                item_start: usize::pdec(r)?,
                item_end: usize::pdec(r)?,
                ty: String::pdec(r)?,
                params: Vec::pdec(r)?,
                fnret: Vec::pdec(r)?,
                has_self: bool::pdec(r)?,
                pos: {
                    let mut pos = [0; 4];
                    for (p, b) in pos.iter_mut().zip(r.take(16)?.chunks_exact(4)) {
                        *p = u32::from_le_bytes(b.try_into().ok()?);
                    }
                    pos
                },
            });
        }
        let mut f = FileIndex {
            lines: Default::default(),
            positions: Default::default(),
            locals: Default::default(),
            lib: true,
            in_src: true,
            krate: 0,
            slim: true,
            text: String::new(),
            module: path.to_vec(),
            defs,
            uses: Vec::pdec(r)?,
            use_syms: Vec::pdec(r)?,
            impls: Vec::pdec(r)?,
            derives: Vec::pdec(r)?,
            toks: vec![],
            idents: Default::default(),
            cfg_sites: vec![],
            use_at: vec![],
            macros: vec![],
            name_ix: vec![],
            owner_ix: vec![],
            names: vec![],
            retained: None,
            inactive: vec![],
            features: None,
        };
        f.index_names();
        Some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_index_matches_by_module_and_contents_without_touching_disk() {
        let root = std::env::temp_dir().join(format!("zust-bundled-index-{}", std::process::id()));
        let source = "pub struct Value;\n";
        let path = vec![String::from("module")];
        let mut bundle = vec![];
        LibraryCache::bundle(&mut bundle, String::from("pub fn first() {}"), vec![]);
        LibraryCache::bundle(&mut bundle, source.into(), path.clone());
        let cache = LibraryCache::new(Some(root.clone())).with_bundle(bundle.leak());
        let file = root.join("relocated.rs");
        let hit = cache.index(&file, source.into(), path.clone());
        assert_eq!(hit.defs[0].name, "Value");
        assert_eq!(&*hit.defs[0].module, &path);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let moved = cache.index(&file, source.into(), vec![]);
        assert!(moved.defs[0].module.is_empty());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        let edited = cache.index(&file, String::from("pub struct Other;"), path);
        assert_eq!(edited.defs[0].name, "Other");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cached_module_syntax_matches_only_identical_source() {
        let dir = std::env::temp_dir().join(format!("zust-module-cache-{}", std::process::id()));
        let cache = WorkspaceCache::new(dir.clone()).unwrap();
        let file = dir.join("lib.rs");
        let mut source = IndexSource::from("mod one;".to_string());
        let result = (vec![(vec![], "one".to_string(), None)], vec![]);
        assert_eq!(cache.layout(&file, &mut source, |_| result.clone()), result);
        assert_eq!(cache.layout(&file, &mut source, |_| panic!()), result);
        let mut changed = IndexSource::from("mod two;".to_string());
        let second = (vec![(vec![], "two".to_string(), None)], vec![]);
        assert_eq!(cache.layout(&file, &mut changed, |_| second.clone()), second);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn workspace_reload_checks_source_module_and_features() {
        let dir = std::env::temp_dir().join(format!("zust-workspace-index-{}", std::process::id()));
        let cache = WorkspaceCache::new(dir.clone()).unwrap();
        let path = dir.join("sample.rs");
        let slot = dir.join(format!("{:032x}", text_key(path.as_os_str().as_encoded_bytes())));
        let src = r#"
            use crate::other::Widget as Alias;
            #[cfg(feature = "on")] #[derive(Debug)] struct 東京(Alias);
            #[cfg(feature = "off")] struct Disabled;
            macro_rules! make { () => { 東京 } }
            // private-comment
        "#;
        let make = |s: &str, module: &str, features: Option<Vec<String>>| {
            cache.index(&path, s.to_string().into(), vec![module.into()], features)
        };
        let on = Some(vec!["on".to_string()]);
        let expected = make(src, "mod1", on.clone());
        let bytes = std::fs::read(&slot).unwrap();
        assert!(!bytes.windows(15).any(|b| b == b"private-comment"));
        let cached = FileIndex::load_workspace(&bytes[16..], &expected.module, text_key(src.as_bytes())).unwrap();
        assert!(!cached.lib && cached.slim && cached.text.is_empty() && !cached.names.is_empty());
        assert_eq!(cached.names, expected.names);
        assert_eq!(cached.inactive, expected.inactive);
        assert_eq!(cached.use_syms, expected.use_syms);
        assert_eq!(cached.derives, expected.derives);
        assert_eq!(format!("{:?}", cached.defs), format!("{:?}", expected.defs));
        let fresh = expected.reload(src.into());
        let hit = make(src, "mod1", on.clone()).reload(src.into());
        assert_eq!(hit.features, on);
        assert_eq!(hit.cfg_sites, fresh.cfg_sites);
        assert_eq!(hit.use_at, fresh.use_at);
        assert_eq!(hit.macros, fresh.macros);
        assert_eq!(hit.idents, fresh.idents);
        assert!(hit.defs.iter().any(|d| d.name == "東京"));
        assert!(!hit.defs.iter().any(|d| d.name == "Disabled"));
        assert!(!make(src, "mod1", Some(vec![])).defs.iter().any(|d| d.name == "東京"));
        assert!(make(src, "mod1", None).defs.iter().any(|d| d.name == "Disabled"));
        let moved = make(src, "mod2", None);
        assert!(moved.defs.iter().all(|d| d.module.first().unwrap() == "mod2"));
        let changed = make("struct Other;", "mod2", None);
        assert_eq!(changed.defs[0].name, "Other");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        for mut damaged in [bytes.clone(), bytes[..bytes.len() / 2].to_vec(), vec![0]] {
            damaged[0] ^= 1;
            std::fs::write(&slot, &damaged).unwrap();
            assert_eq!(make(src, "mod1", on.clone()).names, expected.names);
            assert_eq!(std::fs::read(&slot).unwrap(), bytes);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn round_trip_library_contents_and_invalidate_by_module_and_source() {
        let root = std::env::temp_dir().join(format!("zust-library-index-{}", std::process::id()));
        let cache = LibraryCache::new(Some(root.clone()));
        let file = root.join("src.rs");
        let src = r#"
            pub mod m {
                pub use other::{A, B as Renamed};
                #[derive(Clone)] pub struct Point<T> { pub value: T }
                impl<T> Point<T> {
                    pub fn map<F: Fn(T) -> u32>(&self, f: F) -> u32 { 1 }
                }
                pub enum Color { Blue, Red }
                pub type Alias<T> = Option<T>;
                pub const 東京: u32 = 42;
            }
        "#;
        let path = vec!["demo".to_string()];
        let f = cache.index(&file, src.into(), path.clone());
        let key = text_key(file.as_os_str().as_encoded_bytes());
        let slot = root.join(format!("{key:032x}"));
        let g = LibraryCache::read(&slot, src, &path).unwrap();
        assert!(!g.defs.is_empty());
        assert!(g.lib && g.slim && g.in_src && g.text.is_empty());
        assert_eq!(format!("{:?}", f.defs), format!("{:?}", g.defs));
        assert_eq!(g.name_ix, f.name_ix);
        assert_eq!(g.owner_ix, f.owner_ix);
        assert_eq!(g.impls, f.impls);
        assert_eq!(g.derives, f.derives);
        assert_eq!(g.uses, f.uses);
        assert_eq!(g.use_syms, f.use_syms);
        assert!(LibraryCache::read(&slot, src, &[]).is_none());
        let new = src.replace("Blue", "Gray");
        assert!(LibraryCache::read(&slot, &new, &path).is_none());
        let mut bytes = std::fs::read(&slot).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&slot, &bytes).unwrap();
        assert!(LibraryCache::read(&slot, src, &path).is_none());
        for n in [0, 15, 16, bytes.len() - 1] {
            std::fs::write(&slot, &bytes[..n]).unwrap();
            assert!(LibraryCache::read(&slot, src, &path).is_none());
        }
        assert!(cache.index_bytes(&file, vec![0xff], path.clone()).is_none());
        let replaced = cache.index(&file, new.clone(), path.clone());
        assert!(replaced.defs.iter().any(|d| d.name == "Gray"));
        assert!(LibraryCache::read(&slot, &new, &path).is_some());
        std::fs::remove_dir_all(root).unwrap();
    }
}
