//! Expressions shaped like a constant a `&` promotes to static data, and named constants of such values, which rustc
//! rejects (#433). An rvalue is lowered as any other expression before it is promoted, and a named constant whose
//! value the promotion's walk does not accept (a part of another type than expected, a field missing or twice, a
//! constructor of other arguments) is lowered at the use: either way the error is the lowering's. The last column
//! says what main gives: the same error, or none ("accepted": main promoted the value without lowering it, cutting a
//! part to the type expected there or filling a missing field with zeros)

#[test]
fn invalid_promotable_shapes_give_the_lowering_s_error() {
    // (name, source, the error, main: "same" / "accepted")
    let cases: &[(&str, &str, &str, &str)] = &[
        ("repeat_elem_type", "\nfn main() { let r: &[u8; 2] = &[1000u16; 2]; println!(\"{:?}\", r); }\n", "2:33: mismatched types: expected `&[u8; 2]`, found `&[u16; 2]`", "same"),
        ("repeat_lit_range", "\nfn main() { let r: &[u8; 2] = &[1000; 2]; println!(\"{:?}\", r); }\n", "2:33: literal out of range for `u8`", "same"),
        ("repeat_local_len", "\nfn main() { let n = 3; let r: &[u8; 2] = &[7; n]; println!(\"{:?}\", r); }\n", "2:47: attempt to use a non-constant value in a constant (E0435)", "same"),
        ("repeat_not_copy", "#[derive(Debug)] struct D(u64);\nfn main() { let r: &[D; 2] = &[D(7); 2]; println!(\"{:?}\", r); }\n", "2:32: the trait bound `D: Copy` is not satisfied (E0277)", "same"),
        ("repeat_const_len", "const N: usize = 3;\nfn main() { let r: &[u8; 2] = &[0; N]; println!(\"{:?}\", r); }\n", "2:33: mismatched types: expected `&[u8; 2]`, found `&[u8; 3]`", "same"),
        ("ref_ref_elem", "\nfn main() { let r: &&u8 = &&1000u16; println!(\"{:?}\", r); }\n", "2:29: mismatched types: expected `&&u8`, found `&&u16`", "same"),
        ("tuple_ref_elem", "\nfn main() { let r: &(u8, &u8) = &(1u8, &300u16); println!(\"{:?}\", r); }\n", "2:41: mismatched types: expected `&u8`, found `&u16`", "same"),
        ("ref_for_mut_ref", "\nfn main() { let r: &&mut u8 = &&1u8; println!(\"{:?}\", r); }\n", "2:33: mismatched types: expected `&&mut u8`, found `&&u8`", "same"),
        ("struct_missing_ref_field", "#[derive(Debug)] struct S { x: &'static u8, y: u8 }\nfn main() { let r = &S { x: &1u8 }; println!(\"{:?}\", r); }\n", "2:22: missing fields in initializer of `S`", "same"),
        ("array_of_refs_elem", "\nfn main() { let r: &[&u8; 1] = &[&1000u16]; println!(\"{:?}\", r); }\n", "2:35: mismatched types: expected `&u8`, found `&u16`", "same"),
        ("some_elem", "\nfn main() { let r: &Option<u8> = &Some(300u16); println!(\"{:?}\", r); }\n", "2:40: mismatched types: expected `u8`, found `u16`", "accepted"),
        ("const_in_tuple", "const W: u16 = 300;\nfn main() { let r: &(u8, u8) = &(1, W); println!(\"{:?}\", r); }\n", "2:37: mismatched types: expected `u8`, found `u16`", "accepted"),
        ("array_elem", "\nfn main() { let r: &[u8; 2] = &[1000u16, 7u16]; println!(\"{:?}\", r); }\n", "2:33: mismatched types: expected `u8`, found `u16`", "accepted"),
        ("tuple_elem", "\nfn main() { let r: &(u8, u8) = &(300u16, 1u8); println!(\"{:?}\", r); }\n", "2:34: mismatched types: expected `u8`, found `u16`", "accepted"),
        ("struct_field_type", "#[derive(Debug)] struct S { a: u8 }\nfn main() { let r = &S { a: 300u16 }; println!(\"{:?}\", r); }\n", "2:29: mismatched types: expected `u8`, found `u16`", "accepted"),
        ("struct_unknown_field", "#[derive(Debug)] struct S { a: u8 }\nfn main() { let r = &S { a: 1, b: 2 }; println!(\"{:?}\", r); }\n", "2:35: struct `S` has no field named `b`", "same"),
        ("struct_duplicate_field", "#[derive(Debug)] struct S { a: u8 }\nfn main() { let r = &S { a: 1, a: 2 }; println!(\"{:?}\", r); }\n", "2:35: field `a` specified more than once", "accepted"),
        ("struct_missing_field", "#[derive(Debug)] struct S { a: u8, b: u8 }\nfn main() { let r = &S { a: 1 }; println!(\"{:?}\", r); }\n", "2:22: missing fields in initializer of `S`", "accepted"),
        ("tuple_arity", "\nfn main() { let r: &(u8, u8) = &(1, 2, 3); println!(\"{:?}\", r); }\n", "2:34: mismatched types: expected `&(u8, u8)`, found `&(i32, i32, i32)`", "accepted"),
        ("ctor_arity", "#[derive(Debug)] struct T(u8, u8);\nfn main() { let r = &T(1); println!(\"{:?}\", r); }\n", "2:22: this struct takes 2 fields", "accepted"),
        ("array_len", "\nfn main() { let r: &[u8; 3] = &[1, 2]; println!(\"{:?}\", r); }\n", "2:33: mismatched types: expected `&[u8; 3]`, found `&[u8; 2]`", "same"),
        ("neg_unsigned", "\nfn main() { let r: &u8 = &-1; println!(\"{:?}\", r); }\n", "2:27: unsupported unary operator for `u8`", "same"),
        ("int_for_bool", "\nfn main() { let r: &bool = &1; println!(\"{:?}\", r); }\n", "2:29: mismatched types: expected `&bool`, found `&i32`", "accepted"),
        ("str_for_char", "\nfn main() { let r: &char = &\"a\"; println!(\"{:?}\", r); }\n", "2:29: mismatched types: expected `&char`, found `&&str`", "same"),
        ("char_for_u8", "\nfn main() { let r: &u8 = &'a'; println!(\"{:?}\", r); }\n", "2:27: mismatched types: expected `&u8`, found `&char`", "accepted"),
        ("float_for_int", "\nfn main() { let r: &u32 = &1.5; println!(\"{:?}\", r); }\n", "2:28: mismatched types: expected `&u32`, found `&f64`", "same"),
        ("nested_struct_missing", "#[derive(Debug)] struct I { a: u8, b: u8 } #[derive(Debug)] struct O { i: I }\nfn main() { let r = &O { i: I { a: 1 } }; println!(\"{:?}\", r); }\n", "2:29: missing fields in initializer of `I`", "accepted"),
        ("variant_arity", "\nfn main() { let r: &Option<u8> = &Some(1, 2); println!(\"{:?}\", r); }\n", "2:35: variant `Some` takes 1 fields", "accepted"),
        ("const_missing_field", "#[derive(Debug)] struct S { a: u8, b: u8 } const C: S = S { a: 1 };\nfn main() { let r = &C; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:1: missing fields in initializer of `S`", "accepted"),
        ("const_field_of_missing", "#[derive(Debug)] struct S { a: u8, b: u8 } const C: S = S { a: 1 };\nfn main() { let r = &C.b; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:1: missing fields in initializer of `S`", "accepted"),
        ("const_duplicate_field", "#[derive(Debug)] struct S { a: u8 } const C: S = S { a: 1, a: 2 };\nfn main() { let r = &C; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:17: field `a` specified more than once", "accepted"),
        ("const_tuple_elem", "const C: (u8, u8) = (1, 300u16);\nfn main() { let r = &C; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:6: mismatched types: expected `u8`, found `u16`", "accepted"),
        ("const_repeat_range", "const C: [u8; 2] = [1000; 2];\nfn main() { let r = &C; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:2: literal out of range for `u8`", "same"),
        ("const_ctor_arity", "#[derive(Debug)] struct T(u8, u8); const C: T = T(1);\nfn main() { let r = &C; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:1: this struct takes 2 fields", "accepted"),
        ("const_nested_missing", "#[derive(Debug)] struct I { a: u8, b: u8 } #[derive(Debug)] struct O { i: I } const C: O = O { i: I { a: 1 } };\nfn main() { let r = &C; println!(\"{:?}\", r); }\n", "0:1: in constant `C`: 2:9: missing fields in initializer of `I`", "accepted"),
    ];
    let dir = std::env::temp_dir().join(format!("promote_sweep_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut bad = vec![];
    for (name, src, want, _) in cases {
        let got = zustc::session::build(src, &dir.join(name), false, None).err().unwrap_or_default();
        if got.trim() != *want {
            bad.push(format!("{name}: got {got:?}, want {want:?}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
