//! A previous successful match is useful for large, rarely used macro
//! definitions imported from dependencies. Keep just the byte range of the
//! winning arm. Argument parsing, binding, transcription, hygiene and
//! diagnostics still run on the current invocation.
use super::{BAD_DEF, BAD_FOLLOW, BAD_FRAGMENT, DefinitionSite, HashMap, OPAQUE_FRAGMENT, Rule, Rules, RulesCell, parse_rules};
use crate::key::{Key, KeyHasher, text_key};
use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub(super) const MIN_BYTES: usize = 4096;
const MAX_ENTRIES: usize = 4096;
type Entries = HashMap<Key, (u32, u32)>;

pub struct ArmCache {
    path: PathBuf,
    cid: Key,
    previous: OnceCell<Entries>,
    next: RefCell<Entries>,
}

impl ArmCache {
    pub fn new(path: PathBuf, cid: Key) -> Self {
        Self { path, cid, previous: Default::default(), next: Default::default() }
    }

    fn load(&self) -> Option<Entries> {
        if std::fs::metadata(&self.path).ok()?.len() > (MAX_ENTRIES * 24 + 16) as u64 {
            return None;
        }
        let bytes = std::fs::read(&self.path).ok()?;
        let (body, digest) = bytes.split_at_checked(bytes.len().checked_sub(16)?)?;
        if body.len() % 24 != 0 || digest != text_key(body).to_le_bytes() {
            return None;
        }
        let mut entries = Entries::default();
        for chunk in body.chunks_exact(24) {
            let key = Key::from_le_bytes(chunk[..16].try_into().ok()?);
            let start = u32::from_le_bytes(chunk[16..20].try_into().ok()?);
            let end = u32::from_le_bytes(chunk[20..].try_into().ok()?);
            entries.insert(key, (start, end));
        }
        Some(entries)
    }

    pub fn save(self) {
        let next = self.next.into_inner();
        if next.is_empty() || self.previous.get() == Some(&next) || invalid_definition() {
            return;
        }
        let mut bytes = Vec::with_capacity(next.len() * 24 + 16);
        for (key, (start, end)) in next {
            bytes.extend_from_slice(&key.to_le_bytes());
            bytes.extend_from_slice(&start.to_le_bytes());
            bytes.extend_from_slice(&end.to_le_bytes());
        }
        let digest = text_key(&bytes);
        bytes.extend_from_slice(&digest.to_le_bytes());
        let tmp = self.path.with_extension(format!("arms.{}.tmp", std::process::id()).as_str());
        let _ = crate::fsw::replace(tmp, self.path, &bytes);
    }
}

fn invalid_definition() -> bool {
    BAD_DEF.with(|c| c.get()) || BAD_FRAGMENT.with(|c| c.borrow().is_some()) || BAD_FOLLOW.with(|c| c.borrow().is_some())
}

#[derive(Default)]
pub(super) struct Choice(OnceCell<(Rc<RulesCell>, Key, Rc<[Rule]>)>);

impl Choice {
    pub(super) fn select<'a, 's>(
        &'a self, set: &'a Rules, cache: Option<&ArmCache>, args: impl FnOnce() -> (&'s str, u16),
    ) -> &'a Rc<[Rule]> {
        // Only appended definitions. A local macro or a lint that needs
        // all arms continues to see the complete definition.
        let (Some(cache), Some((inner, edition, external, site))) = (cache, &set.0.later) else {
            return set.get();
        };
        if inner.len() < MIN_BYTES || inner.len() > u32::MAX as usize {
            return set.get();
        }
        let (arguments, call_edition) = args();
        if arguments.contains(OPAQUE_FRAGMENT) {
            return set.get();
        }
        let (source, _, rules) = self.0.get_or_init(|| {
            let mut key = KeyHasher::new();
            let def = set.0.digest.get_or_init(|| text_key(inner.as_bytes()));
            key.add(&("macro-arm-v1", cache.cid, def, edition, external, arguments, call_edition));
            let key = key.finish();
            let matched = || {
                let entries = cache.previous.get_or_init(|| cache.load().unwrap_or_default());
                let &(start, end) = entries.get(&key)?;
                let text = inner.get(start as usize..end as usize)?;
                let mut found = parse_rules(text, *edition, *external, None).ok()?;
                let [arm] = found.as_mut_slice() else { return None };
                arm.source = Some((start, end));
                // proc_macro2 spans now start at the matcher. Translate the
                // definition-site map from this expansion, never the last one.
                arm.site = site.as_ref().map(|site| Rc::new(DefinitionSite {
                    source: site.source.map(|at| at + start as usize),
                    expanded: site.expanded.iter().filter_map(|&(at, line, col)| {
                        (at < end as usize).then_some((at.checked_sub(start as usize)?, line, col))
                    }).collect(),
                }));
                Some(found.into())
            };
            (set.0.clone(), key, matched().unwrap_or_else(|| set.get().clone()))
        });
        if Rc::ptr_eq(source, &set.0) { rules } else { set.get() }
    }

    pub(super) fn remember(&self, cache: Option<&ArmCache>, rules: &Rc<[Rule]>, matched: &Rule) {
        if let Some((_, key, chosen)) = self.0.get()
            && Rc::ptr_eq(chosen, rules)
            && let Some(range) = matched.source
            && let Some(cache) = cache
        {
            let mut next = cache.next.borrow_mut();
            if next.len() < MAX_ENTRIES {
                next.insert(*key, range);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macro_spans::MacroSpans;

    fn input(leading: &str) -> String {
        format!("/*{padding}*/\n{leading}\n($x:ident) => {{ stringify!($x) }};\n($e:expr) => {{ $e }};", padding = "a".repeat(MIN_BYTES))
    }

    #[test]
    fn matches_need_the_same_definition_arguments_editions_and_compiler() {
        let path = std::env::temp_dir().join(format!("zust-arms-key-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let inner = input("(first) => { 1 };");
        let cache = ArmCache::new(path.clone(), 7);
        let first = Rules::later(&inner, 2021, true, None);
        let choice = Choice::default();
        let rules = choice.select(&first, Some(&cache), || ("second", 2021));
        assert_eq!(rules.len(), 3);
        choice.remember(Some(&cache), rules, &rules[1]);
        cache.save();

        let count = |src: &str, args: &str, def: u16, call: u16, cid: Key| {
            let cache = ArmCache::new(path.clone(), cid);
            let set = Rules::later(src, def, true, None);
            let n = Choice::default().select(&set, Some(&cache), || (args, call)).len();
            assert_eq!(set.0.rules.get().is_none(), n == 1);
            n
        };
        assert_eq!(count(&inner, "second", 2021, 2021, 7), 1);
        assert_eq!(count(&inner, "first", 2021, 2021, 7), 3);
        assert_eq!(count(&inner, "second", 2024, 2021, 7), 3);
        assert_eq!(count(&inner, "second", 2021, 2018, 7), 3);
        assert_eq!(count(&inner, "second", 2021, 2021, 8), 3);
        assert_eq!(count(&input("(second) => { 2 };"), "second", 2021, 2021, 7), 3);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[16] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(count(&inner, "second", 2021, 2021, 7), 3);
        std::fs::write(&path, &bytes[..12]).unwrap();
        assert_eq!(count(&inner, "second", 2021, 2021, 7), 3);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn expansion_uses_current_definition_locations_after_a_move() {
        let path = std::env::temp_dir().join(format!("zust-arms-locations-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let expand = |line: &str, cache: Option<&ArmCache>| {
            let inner = input("(first) => { 1 };");
            let text = format!("{line}fn f() {{ let _ = m!(second); }}\n{}macro_rules! m {{ {inner} }}", super::super::DEP_MACROS_MARKER);
            let cfg = crate::cfg::CfgSet { edition: 2021, ..Default::default() };
            let mut spans = MacroSpans::new(2021).with_locations();
            let expanded = super::super::expand_workspace_cached(&text, &cfg, &[], None, Some(&mut spans), &mut String::new(), cache).unwrap();
            (expanded.unwrap(), spans)
        };
        let cache = ArmCache::new(path.clone(), 1);
        assert_eq!(expand("", Some(&cache)), expand("", None));
        assert_eq!(cache.next.borrow().len(), 1);
        cache.save();
        let cache = ArmCache::new(path.clone(), 1);
        let shifted = "// 日本語\n\n";
        assert_eq!(expand(shifted, Some(&cache)), expand(shifted, None));
        assert_eq!(cache.previous.get(), Some(&*cache.next.borrow()));
        let _ = std::fs::remove_file(&path);
    }
}
