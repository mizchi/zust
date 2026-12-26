//! Identifier spelling after cfg and before name resolution and macro matching.
use super::parens;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;
use unicode_security::general_security_profile::IdentifierType;
use unicode_security::{GeneralSecurityProfile, is_potential_mixed_script_confusable_char, mixed_script::AugmentedScriptSet, skeleton};

pub(super) fn prepare(
    src: &str, externs: &mut [(usize, String)], deps: &mut crate::front::DepMemo, own_lines: usize,
) -> Result<Option<String>, String> {
    // Active extern crate items removed during configuration are recorded separately from the source.
    for (at, item) in externs.iter() {
        if !item.is_ascii() {
            let t = crate::lexer::tokenize(item.as_bytes());
            if let Some(&(_, a, b)) = t.get(2) && !item[a..b].is_ascii() {
                let line = src.get(..*at).unwrap_or(src).matches('\n').count() + 1;
                return Err(format!("{line}:1: cannot load a crate with a non-ascii name `{}`", &item[a..b]));
            }
        }
    }
    if src.is_ascii() || deps.ascii_identifiers(src, own_lines) {
        return Ok(None);
    }
    let deny = |name: &str| (src.contains(name) || src.contains("warnings"))
        && parens::denied(parens::crate_levels_in_group(src, name, "", (1, false)));
    let uncommon = deny("uncommon_codepoints");
    let confusables = deny("confusable_idents");
    let mixed = deny("mixed_script_confusables");
    let mut skeletons = HashMap::<String, String>::new();
    let mut scripts = Vec::<(AugmentedScriptSet, usize, bool)>::new();
    let mut out = String::new();
    let mut last = 0;
    let mut next_extern = 0;
    let report = |at: usize, msg| {
        let line = src[..at].matches('\n').count() + 1;
        let col = src[..at].rsplit('\n').next().unwrap().chars().count() + 1;
        format!("{line}:{col}: {msg}")
    };
    for &(kind, a, b) in crate::lexer::tokenize_shared(src.as_bytes()).iter() {
        if kind != 0 { continue; }
        let original = &src[a..b];
        let mut name = original;
        let normalized;
        if !original.is_ascii() {
            normalized = original.nfc().collect::<String>();
            name = &normalized;
            if name != original {
                // Only identifier tokens change. Preserve literals and comments and
                // translate the offsets of blanked declarations after each edit.
                while next_extern < externs.len() && externs[next_extern].0 < b {
                    externs[next_extern].0 = externs[next_extern].0 - last + out.len();
                    next_extern += 1;
                }
                out.push_str(&src[last..a]);
                out.push_str(name);
                last = b;
            }
            for c in name.chars().filter(|c| !c.is_ascii()) {
                if !c.identifier_allowed() {
                    if uncommon {
                        let reason = if matches!(c.identifier_type(), Some(IdentifierType::Not_NFKC)) {
                            "a non normalized (NFKC) character"
                        } else {
                            "uncommon characters"
                        };
                        return Err(report(a, format!("identifier contains {reason}: '{c}'")));
                    }
                    continue;
                }
                if mixed {
                    let set = AugmentedScriptSet::for_char(c);
                    if set.is_all() || set == AugmentedScriptSet::for_char('a') { continue; }
                    let suspicious = is_potential_mixed_script_confusable_char(c);
                    if let Some(entry) = scripts.iter_mut().find(|entry| entry.0 == set) {
                        entry.2 &= suspicious;
                    } else {
                        scripts.push((set, a, suspicious));
                    }
                }
            }
        }
        if confusables {
            let key = skeleton(name).collect::<String>();
            let prior = skeletons.entry(key).or_insert_with(|| name.to_string());
            if prior != name && (!prior.is_ascii() || !name.is_ascii()) {
                return Err(report(a, format!("found both `{prior}` and `{name}` as identifiers, which look alike")));
            }
        }
    }
    for &(set, pos, suspicious) in &scripts {
        if suspicious && !scripts.iter().any(|&(other, _, all_suspicious)| {
            let mut common = set;
            common.intersect_with(other);
            !all_suspicious && !common.is_empty()
        }) {
            return Err(report(pos, format!("the usage of Script Group `{set}` in this crate consists solely of mixed script confusables")));
        }
    }
    if last == 0 { return Ok(None); }
    for (at, _) in &mut externs[next_extern..] {
        *at = *at - last + out.len();
    }
    out.push_str(&src[last..]);
    Ok(Some(out))
}
