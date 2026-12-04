use std::collections::BTreeMap;
use zust_ide::navigate::{FileIndex, Item};
use zust_ide::symbols::{SymKind, match_score};
use zust_syntax::{lexer::use_completion_path, prep::std_rename_of};

// The playground's prelude source is flat. Record the public paths for the APIs
// offered in browser completion and use the prelude index for their symbol kinds.
const MODULES: &[(&str, &[&str])] = &[
    ("borrow", &["Borrow", "BorrowMut", "Cow", "ToOwned"]),
    ("boxed", &["Box"]),
    ("cell", &["Cell", "LazyCell", "OnceCell", "Ref", "RefCell", "RefMut"]),
    ("cmp", &["Eq", "Ord", "Ordering", "PartialEq", "PartialOrd", "Reverse", "max", "min"]),
    ("collections", &["BTreeMap", "BTreeSet", "BinaryHeap", "HashMap", "HashSet", "VecDeque"]),
    ("collections::binary_heap", &["BinaryHeap", "PeekMut"]),
    ("collections::btree_map", &["BTreeMap"]),
    ("collections::btree_set", &["BTreeSet"]),
    ("collections::hash_map", &["HashMap"]),
    ("collections::hash_set", &["HashSet"]),
    ("collections::vec_deque", &["VecDeque"]),
    ("convert", &["AsMut", "AsRef", "From", "Into", "TryFrom", "TryInto"]),
    ("default", &["Default"]),
    ("error", &["Error"]),
    ("ffi", &["CStr", "CString"]),
    ("fmt", &["Arguments", "Debug", "Display", "Formatter", "Write"]),
    ("hash", &["BuildHasher", "Hash", "Hasher"]),
    ("io", &["BufRead", "BufReader", "BufWriter", "Error", "ErrorKind", "Read", "Result", "Seek", "SeekFrom", "Write", "stderr", "stdin", "stdout"]),
    ("iter", &["DoubleEndedIterator", "ExactSizeIterator", "Extend", "FromIterator", "IntoIterator", "Iterator"]),
    ("marker", &["Copy", "PhantomData", "PhantomPinned", "Send", "Sized", "Sync"]),
    ("mem", &["ManuallyDrop", "MaybeUninit", "align_of", "drop", "forget", "replace", "size_of", "swap", "take"]),
    ("ops", &["Add", "Bound", "ControlFlow", "Deref", "DerefMut", "Div", "Drop", "Index", "IndexMut", "Mul", "Range", "RangeBounds", "RangeFrom", "RangeFull", "RangeInclusive", "RangeTo", "Sub"]),
    ("option", &["Option"]),
    ("pin", &["Pin"]),
    ("ptr", &["NonNull"]),
    ("rc", &["Rc"]),
    ("result", &["Result"]),
    ("string", &["String", "ToString"]),
    ("sync", &["Arc", "Mutex", "MutexGuard", "OnceLock", "RwLock", "RwLockReadGuard", "RwLockWriteGuard"]),
    ("sync::atomic", &["AtomicBool", "AtomicI32", "AtomicIsize", "AtomicPtr", "AtomicU32", "AtomicUsize", "Ordering"]),
    ("time", &["Duration"]),
    ("vec", &["Vec"]),
];

pub fn complete(index: &FileIndex, offset: usize, prelude: &FileIndex) -> Option<(Vec<Item>, bool)> {
    let (path, prefix) = use_completion_path(&index.text, offset)?;
    let (root, segments) = path.split_first()?;
    if root != "std" || index.defs.iter().any(|d| {
        d.kind == SymKind::Module && d.module.is_empty() && d.name == "std"
    }) {
        return None;
    }

    let module = segments.join("::");
    let child_prefix = if module.is_empty() { String::new() } else { format!("{module}::") };
    let detail = path.join("::");
    let mut candidates = BTreeMap::new();
    for &(path, exports) in MODULES {
        let leaf = path.rsplit("::").next().unwrap_or(path);
        if path == module {
            for &name in exports {
                let kind = match (leaf, name) {
                    ("io", "Result") => Some(SymKind::TypeAlias),
                    ("boxed", "Box") => Some(SymKind::Struct),
                    _ if name.starts_with(|c: char| c.is_ascii_lowercase()) => Some(SymKind::Function),
                    _ => {
                        let name = if (leaf, name) == ("io", "Error") {
                            "IoError"
                        } else {
                            std_rename_of(leaf, name).unwrap_or(name)
                        };
                        prelude.defs.iter()
                            .find(|d| d.owner.is_empty() && d.name == name)
                            .map(|d| d.kind)
                    }
                };
                candidates.insert(name, kind);
            }
        } else if let Some(child) = path.strip_prefix(&child_prefix) {
            let name = child.split("::").next().unwrap_or(child);
            candidates.insert(name, Some(SymKind::Module));
        } else if let Some(owner) = module.strip_prefix(path).and_then(|rest| rest.strip_prefix("::")) {
            if exports.contains(&owner) {
                let owner = std_rename_of(leaf, owner).unwrap_or(owner);
                for d in prelude.defs.iter().filter(|d| d.owner == owner && d.kind == SymKind::Variant) {
                    candidates.insert(&d.name, Some(d.kind));
                }
            }
        }
    }

    let mut matches = candidates.into_iter().filter_map(|(name, kind)| {
        let score = match_score(prefix, name)?;
        Some((score, Item { label: name.into(), kind, detail: detail.clone(), local: false }))
    }).collect::<Vec<_>>();
    matches.sort_by(|(a, left), (b, right)| (a, left.label.len(), &left.label).cmp(&(b, right.label.len(), &right.label)));
    Some((matches.into_iter().map(|(_, item)| item).collect(), false))
}
