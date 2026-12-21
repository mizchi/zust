//! Built-in lint and group names from Rust 1.100's `rustc -W help` (underscores in attributes).
//! Exclude the compiler-internal unstable test lint.
//! Tool lints have a separate namespace and are checked by their tool.
pub(super) const BUILTIN: &[&str] = &[
    "aarch64_softfloat_neon", "absolute_paths_not_starting_with_crate", "aligned_fields_in_packed",
    "ambiguous_associated_items", "ambiguous_derive_helpers", "ambiguous_glob_imported_traits",
    "ambiguous_glob_imports", "ambiguous_glob_reexports", "ambiguous_import_visibilities",
    "ambiguous_negative_literals", "ambiguous_panic_imports", "ambiguous_wide_pointer_comparisons",
    "anonymous_parameters", "arithmetic_overflow", "array_into_iter", "asm_sub_register", "async_fn_in_trait",
    "bad_asm_style", "bare_trait_objects", "binary_asm_labels", "bindings_with_variant_name", "boxed_slice_into_iter",
    "break_with_label_and_loop", "c_void_returns", "clashing_extern_declarations", "closure_returning_async_block",
    "coherence_leak_check", "conflicting_repr_hints", "confusable_idents", "const_evaluatable_unchecked",
    "const_item_interior_mutations", "const_item_mutation", "dangerous_implicit_autorefs",
    "dangling_pointers_from_locals", "dangling_pointers_from_temporaries", "dead_code", "dead_code_pub_in_binary",
    "default_overrides_default_fields", "deprecated", "deprecated_in_future", "deprecated_llvm_intrinsic",
    "deprecated_safe", "deprecated_safe_2024", "deprecated_where_clause_location", "deref_into_dyn_supertrait",
    "deref_nullptr", "double_negations", "drop_bounds", "dropping_copy_types", "dropping_references",
    "duplicate_features", "duplicate_macro_attributes", "duplicate_tools", "dyn_drop",
    "edition_2024_expr_fragment_specifier", "elided_lifetimes_in_paths", "ellipsis_inclusive_range_patterns",
    "enum_intrinsics_non_enums", "explicit_builtin_cfgs_in_flags", "explicit_outlives_requirements",
    "exported_private_dependencies", "ffi_unwind_calls", "float_literal_f32_fallback", "for_loops_over_fallibles",
    "forbidden_lint_groups", "forgetting_copy_types", "forgetting_references", "function_casts_as_integer",
    "function_item_references", "future_incompatible", "hidden_glob_reexports", "if_let_rescope",
    "ill_formed_attribute_input", "impl_trait_overcaptures", "impl_trait_redundant_captures",
    "implicit_provenance_casts", "improper_ctypes", "improper_ctypes_definitions", "improper_gpu_kernel_arg",
    "incomplete_features", "incomplete_include", "ineffective_unstable_reexports", "ineffective_unstable_trait_impl",
    "inline_no_sanitize", "integer_to_ptr_transmutes", "internal_eq_trait_method_impls", "internal_features",
    "invalid_atomic_ordering", "invalid_doc_attributes", "invalid_from_utf8", "invalid_from_utf8_unchecked",
    "invalid_macro_export_arguments", "invalid_nan_comparisons", "invalid_null_arguments", "invalid_reference_casting",
    "invalid_runtime_symbol_definitions", "invalid_type_param_default", "invalid_value", "irrefutable_let_patterns",
    "keyword_idents", "keyword_idents_2018", "keyword_idents_2024", "large_assignments",
    "late_bound_lifetime_arguments", "legacy_derive_helpers", "let_underscore", "let_underscore_drop",
    "let_underscore_lock", "linker_info", "linker_messages", "long_running_const_eval",
    "macro_expanded_macro_exports_accessed_by_absolute_paths", "macro_use_extern_crate",
    "malformed_diagnostic_attributes", "malformed_diagnostic_filters", "malformed_diagnostic_format_literals",
    "map_unit_fn", "meta_variable_misuse", "method_call_on_diverging_infer_var", "mismatched_lifetime_syntaxes",
    "misplaced_diagnostic_attributes", "missing_abi", "missing_copy_implementations", "missing_debug_implementations",
    "missing_docs", "missing_gpu_kernel_export_name", "missing_unsafe_on_extern", "mixed_script_confusables",
    "multiple_supertrait_upcastable", "must_not_suspend", "mutable_transmutes", "named_arguments_used_positionally",
    "named_asm_labels", "never_type_fallback_flowing_into_unsafe", "no_mangle_const_items", "non_ascii_idents",
    "non_camel_case_types", "non_contiguous_range_endpoints", "non_exhaustive_omitted_patterns", "non_fmt_panics",
    "non_local_definitions", "non_shorthand_field_patterns", "non_snake_case", "non_upper_case_globals",
    "nonstandard_style", "noop_method_call", "opaque_hidden_inferred_bound", "out_of_scope_macro_calls",
    "overflowing_literals", "overlapping_range_endpoints", "path_statements", "patterns_in_fns_without_body",
    "private_bounds", "private_interfaces", "proc_macro_derive_resolution_fallback",
    "ptr_to_integer_transmute_in_consts", "pub_use_of_private_extern_crate", "raw_borrows_via_references",
    "recursion_depth_exceeding_limit", "redundant_imports", "redundant_lifetimes", "redundant_semicolons",
    "refining_impl_trait", "refining_impl_trait_internal", "refining_impl_trait_reachable", "renamed_and_removed_lints",
    "repeated_reprs", "repr_c_enums_larger_than_int", "resolving_to_items_shadowing_supertrait_items",
    "rtsan_nonblocking_async", "rust_2018_compatibility", "rust_2018_idioms", "rust_2021_compatibility",
    "rust_2021_incompatible_closure_captures", "rust_2021_incompatible_or_patterns",
    "rust_2021_prefixes_incompatible_syntax", "rust_2021_prelude_collisions", "rust_2024_compatibility",
    "rust_2024_guarded_string_incompatible_syntax", "rust_2024_incompatible_pat", "rust_2024_prelude_collisions",
    "self_constructor_from_outer_item", "semicolon_in_expressions_from_macros",
    "semicolon_in_expressions_from_non_local_macros", "shadowing_supertrait_items", "single_use_lifetimes",
    "special_module_name", "stable_features", "static_mut_refs", "suspicious_double_ref_op",
    "suspicious_runtime_symbol_definitions", "tail_call_track_caller", "tail_expr_drop_order",
    "text_direction_codepoint_in_comment", "text_direction_codepoint_in_literal", "trivial_bounds", "trivial_casts",
    "trivial_numeric_casts", "type_alias_bounds", "tyvar_behind_raw_pointer", "uncommon_codepoints",
    "unconditional_panic", "unconditional_recursion", "uncovered_param_in_projection", "undropped_manually_drops",
    "unexpected_cfgs", "unfulfilled_lint_expectations", "ungated_async_fn_track_caller", "uninhabited_static",
    "unit_bindings", "unknown_crate_types", "unknown_diagnostic_attributes", "unknown_lints",
    "unknown_or_malformed_diagnostic_attributes", "unnameable_test_items", "unnameable_types", "unnecessary_transmutes",
    "unpredictable_function_pointer_comparisons", "unqualified_local_imports", "unreachable_cfg_select_predicates",
    "unreachable_code", "unreachable_patterns", "unreachable_pub", "unsafe_attr_outside_unsafe", "unsafe_code",
    "unsafe_op_in_unsafe_fn", "unstable_features", "unstable_name_collisions", "unstable_syntax_pre_expansion",
    "unsupported_calling_conventions", "unused", "unused_allocation", "unused_assignments",
    "unused_associated_type_bounds", "unused_attributes", "unused_braces", "unused_comparisons",
    "unused_crate_dependencies", "unused_doc_comments", "unused_extern_crates", "unused_features",
    "unused_import_braces", "unused_imports", "unused_labels", "unused_lifetimes", "unused_macro_rules",
    "unused_macros", "unused_must_use", "unused_mut", "unused_parens", "unused_qualifications", "unused_results",
    "unused_unsafe", "unused_variables", "unused_visibilities", "useless_deprecated", "useless_ptr_null_checks",
    "uses_power_alignment", "varargs_without_pattern", "variant_size_differences", "warnings", "while_true",
    "x86_softfloat_sse",
];

use super::parens;

fn denied(src: &str, name: &str, group: &str) -> bool {
    parens::denied(parens::crate_levels_in_group(src, name, group, (1, false)))
}

/// Validate attributes before the test harness or module expansion discards them.
/// A tool's own lint names are intentionally opaque.
pub(super) fn attribute(src: &str, pos: usize, inner: bool, raw: &str) -> Option<String> {
    let text = crate::cfg::blank_comments(raw);
    let text = text.trim();
    let len = text.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(text.len());
    let (name, rest) = text.split_at(len);
    let input = rest.trim();
    if inner && matches!(text, "core::prelude::v1::test" | "std::prelude::v1::test") {
        return Some("inner macro attributes are unstable (E0658)".into());
    }
    if !matches!(name, "allow" | "warn" | "deny" | "forbid" | "expect" | "should_panic" | "ignore") {
        return None;
    }
    if input.starts_with("::") {
        return Some(format!("cannot find attribute `{text}` in this scope"));
    }
    if matches!(name, "should_panic" | "ignore") {
        if input.is_empty() || input.strip_prefix('=').is_some_and(|v| crate::cfg::str_lit(v.trim())) {
            return None;
        }
        if name == "ignore" {
            return Some("valid forms for the attribute are `ignore` and `ignore = \"reason\"`".into());
        }
        if let Some(v) = input.strip_prefix('(').and_then(|x| x.strip_suffix(')'))
            && let [entry] = crate::cfg::attr_entries(v).as_slice()
            && entry.split_once('=').is_some_and(|(key, v)| key.trim() == "expected" && crate::cfg::str_lit(v.trim()))
        {
            return None;
        }
        return Some("malformed `should_panic` attribute input".into());
    }
    if input.starts_with(['{', '[']) {
        return Some("wrong meta list delimiters".into());
    }
    // cfg_attr can place several configured attributes inside the same brackets.
    // Only split at top-level commas, outside lint arguments and reason strings.
    if input.contains(',') {
        let attrs = crate::cfg::attr_entries(text);
        if attrs.len() > 1 {
            return attrs.into_iter().find_map(|attr| attribute(src, pos, inner, attr));
        }
    }
    let entries = crate::cfg::attr_entries(input.strip_prefix('(')?.strip_suffix(')')?);
    for &entry in &entries {
        let entry = entry.trim();
        if entry.split_once('=').is_some_and(|(k, _)| k.trim() == "reason") {
            if entries.len() == 1 && denied(src, "unused_attributes", "unused") {
                return Some("unused attribute".into());
            }
            continue;
        }
        let path: String = entry.chars().filter(|c| !c.is_whitespace()).collect();
        let lint = path.strip_prefix("r#").unwrap_or(&path);
        if lint.contains(['(', '=', '-']) {
            return Some("malformed lint attribute input".into());
        }
        if let Some((tool, _)) = lint.split_once("::") {
            if !matches!(tool, "clippy" | "rustdoc" | "rustfmt" | "diagnostic" | "rust_analyzer" | "miri")
                && !src.contains("register_tool")
            {
                return Some(format!("unknown tool name `{tool}` found in scoped lint: `{lint}`"));
            }
        } else if !inner && matches!(lint, "uncommon_codepoints" | "confusable_idents" | "mixed_script_confusables" | "non_ascii_idents")
            && denied(src, "unused_attributes", "unused")
        {
            return Some(format!("{name}({lint}) is ignored unless specified at crate level"));
        } else if !lint.is_empty() && BUILTIN.binary_search(&lint).is_err() && !matches!(lint, "bad_style" | "bare_trait_object" | "nonstandard_style") {
            if lint == "intra_doc_link_resolution_failure" && denied(src, "renamed_and_removed_lints", "") {
                return Some(format!("lint `{lint}` has been removed: use `rustdoc::broken_intra_doc_links` instead"));
            }
            if denied(src, "unknown_lints", "") && super::written_syntax::level(src, pos, "unknown_lints", "", 1) {
                return Some(format!("unknown lint: `{lint}`"));
            }
        }
    }
    None
}

/// Format strings in diagnostic attributes take named parameters only. Preserve the
/// original offset for multiline strings and skip escaped opening braces.
pub(super) fn diagnostic(src: &str, input: &str) -> Option<(usize, &'static str)> {
    let prefix = input.trim_start().strip_prefix("diagnostic")?.trim_start().strip_prefix("::")?.trim_start();
    let name = prefix.split(|c: char| !(c.is_alphanumeric() || c == '_')).next()?;
    let group = "unknown_or_malformed_diagnostic_attributes";
    if !matches!(name, "do_not_recommend" | "on_unimplemented") {
        return denied(src, "unknown_diagnostic_attributes", group).then_some((0, "unknown diagnostic attribute"));
    }
    if name != "on_unimplemented" || !denied(src, "malformed_diagnostic_format_literals", group) {
        return None;
    }
    for (kind, start, end) in crate::lexer::tokenize(input.as_bytes()) {
        if kind != 2 {
            continue;
        }
        let mut rest = &input[start..end];
        while let Some((_, tail)) = rest.split_once('{') {
            if let Some(after) = tail.strip_prefix('{') {
                rest = after;
                continue;
            }
            let pos = end - tail.len() - 1;
            let (arg, after) = tail.split_once('}')?;
            if arg.contains(':') {
                return Some((pos, "format specifiers are not permitted in diagnostic attributes"));
            }
            if arg.is_empty() || arg.chars().all(|c| c.is_ascii_digit()) {
                return Some((pos, "positional arguments are not permitted in diagnostic attributes"));
            }
            rest = after;
        }
    }
    None
}
