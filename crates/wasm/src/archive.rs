//! Static archives for the in-process Wasm linker. An archive's index is read first, so unused members do not
//! affect the module. Selected relocatable function bodies use the same call relocations as generated Rust code.

use super::*;
use object::read::archive::{ArchiveFile, ArchiveMember};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use wasmparser::{
    BlockType, Encoding, ExternalKind, FunctionBody, KnownCustom, Linking, Operator, Parser, Payload,
    RelocationEntry, RelocationType, SymbolFlags, SymbolInfo, TypeRef, ValType, Validator,
};

type Result<T> = std::result::Result<T, String>;

fn decoded<T>(result: wasmparser::Result<T>) -> Result<T> {
    result.map_err(|error| error.to_string())
}

#[derive(Clone, Copy)]
struct Member<'a> {
    archive: usize,
    offset: u64,
    name: &'a [u8],
    bytes: &'a [u8],
}

impl<'a> Member<'a> {
    fn new(archive: usize, path: &Path, file: &'a [u8], member: ArchiveMember<'a>) -> Result<Self> {
        if member.is_thin() {
            return Err(format!("{}: thin Wasm static archives are unsupported", path.display()));
        }
        let result = Self {
            archive, offset: member.file_range().0, name: member.name(),
            bytes: member.data(file).map_err(|e| format!("{}: {e}", path.display()))?,
        };
        Ok(result)
    }

    fn error(self, path: &Path, error: String) -> String {
        format!("{}({}): {error}", path.display(), String::from_utf8_lossy(self.name))
    }
}

fn index_archive<'a>(id: usize, path: &Path, bytes: &'a [u8], index: &mut HashMap<&'a [u8], Member<'a>>) -> Result<()> {
    let archive_error = |e: object::read::Error| format!("{}: {e}", path.display());
    let archive = ArchiveFile::parse(bytes).map_err(archive_error)?;
    if let Some(symbols) = archive.symbols().map_err(archive_error)? {
        let mut members = HashMap::new();
        for symbol in symbols {
            let symbol = symbol.map_err(archive_error)?;
            let offset = symbol.offset();
            let member = match members.entry(offset.0) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    *entry.insert(Member::new(id, path, bytes, archive.member(offset).map_err(archive_error)?)?)
                }
            };
            index.entry(symbol.name()).or_insert(member);
        }
    } else {
        // GNU ar can package Wasm objects without writing a symbol index. Read their symbol tables without
        // validating or translating unused function bodies.
        for member in archive.members() {
            let member = Member::new(id, path, bytes, member.map_err(archive_error)?)?;
            for symbol in defined_symbols(member.bytes).map_err(|e| member.error(path, e))? {
                index.entry(symbol.as_bytes()).or_insert(member);
            }
        }
    }
    Ok(())
}

fn defined_symbols(bytes: &[u8]) -> Result<Vec<&str>> {
    for entry in Parser::new(0).parse_all(bytes) {
        let Payload::CustomSection(section) = decoded(entry)? else { continue };
        if section.name() != "linking" {
            continue;
        }
        let KnownCustom::Linking(linking) = section.as_known() else { return Err("invalid Wasm linking section".into()) };
        for subsection in linking {
            let Linking::SymbolTable(table) = decoded(subsection)? else { continue };
            let mut names = Vec::new();
            for symbol in table {
                let (flags, name) = match decoded(symbol)? {
                    SymbolInfo::Func { flags, name, .. } | SymbolInfo::Global { flags, name, .. }
                    | SymbolInfo::Event { flags, name, .. } | SymbolInfo::Table { flags, name, .. } => (flags, name),
                    SymbolInfo::Data { flags, name, .. } => (flags, Some(name)),
                    SymbolInfo::Section { .. } => continue,
                };
                if !flags.intersects(SymbolFlags::UNDEFINED | SymbolFlags::BINDING_LOCAL)
                    && let Some(name) = name
                {
                    names.push(name);
                }
            }
            return Ok(names);
        }
    }
    Err("native Wasm object has no linking symbol table".into())
}

/// Pull members for unresolved symbols before dead stripping, including names referenced only from Rust statics.
pub fn link_archives(funcs: &mut Vec<FuncDef>, datas: &[DataDef], used: &[String], paths: &[&Path]) -> Result<()> {
    let files = paths.iter().map(|p| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display())))
        .collect::<Result<Vec<_>>>()?;
    let mut index = HashMap::new();
    for (id, (path, bytes)) in paths.iter().zip(&files).enumerate() {
        index_archive(id, path, bytes, &mut index)?;
    }

    let first_member_function = funcs.len();
    let mut definitions: HashMap<String, (usize, bool)> =
        funcs.iter().enumerate().map(|(i, f)| (f.0.clone(), (i, false))).collect();
    let data_symbols: HashMap<_, _> = datas.iter().map(|d| (d.0.as_str(), &d.2)).collect();
    // A reference in a conventional object calls the memory32 entry of a Rust export, while Rust calls its body.
    let wrappers: HashMap<_, _> = funcs.iter().filter_map(|f| {
        minclif::wasm_export_name(&f.0).map(|name| (name.to_owned(), f.0.clone()))
    }).collect();
    let mut pending: Vec<_> = funcs.iter().filter(|f| f.3).map(|f| f.0.clone()).chain(used.iter().cloned()).collect();
    let mut visited_members = HashSet::new();
    let mut visited_symbols = HashSet::new();
    while let Some(name) = pending.pop() {
        let name = match minclif::wasm_runtime_host_name(&name) {
            Some(host) => host.to_owned(),
            None => name,
        };
        if visited_symbols.contains(&name) {
            continue;
        }
        if let Some(&(position, _)) = definitions.get(&name) {
            pending.extend(funcs[position].2.iter().filter(|r| matches!(r.kind, R_CALL | R_ADDR)).map(|r| r.name.clone()));
            visited_symbols.insert(name);
            continue;
        }
        if let Some(relocs) = data_symbols.get(name.as_str()) {
            pending.extend(relocs.iter().map(|r| r.1.clone()));
            visited_symbols.insert(name);
            continue;
        }
        let Some(&member) = index.get(name.as_bytes()) else {
            visited_symbols.insert(name);
            continue;
        };
        if !visited_members.insert((member.archive, member.offset)) {
            continue;
        }
        let path = paths[member.archive];
        let member_functions = read_object(member.bytes, member.archive, member.offset)
            .map_err(|e| member.error(path, format!("while resolving `{name}`: {e}")))?;
        for (mut function, weak) in member_functions {
            if data_symbols.contains_key(function.0.as_str()) {
                return Err(format!("{}: wasm32 duplicate symbol `{}`", path.display(), function.0));
            }
            let position = if let Some(&(position, previous_weak)) = definitions.get(&function.0) {
                if weak {
                    continue;
                }
                if !previous_weak {
                    return Err(format!("{}: wasm32 duplicate symbol `{}`", path.display(), function.0));
                }
                function.3 |= funcs[position].3;
                position
            } else {
                funcs.len()
            };
            for reloc in &mut function.2 {
                if let Some(wrapper) = wrappers.get(&reloc.name) {
                    reloc.name = wrapper.clone();
                }
            }
            let was_live = visited_symbols.remove(&function.0);
            if function.3 || was_live {
                pending.push(function.0.clone());
            }
            definitions.insert(function.0.clone(), (position, weak));
            if position == funcs.len() {
                funcs.push(function);
            } else {
                funcs[position] = function;
            }
        }
        if !definitions.contains_key(&name) {
            return Err(format!("{}: wasm32 archive member does not define indexed symbol `{name}`", path.display()));
        }
        pending.push(name);
    }
    for function in &funcs[first_member_function..] {
        for reloc in &function.2 {
            if let Some(&(position, _)) = definitions.get(&reloc.name) {
                let code = &funcs[position].1;
                let signature = i64::from_le_bytes(code[..8].try_into().unwrap());
                if signature != reloc.addend {
                    return Err(format!("wasm32: archive function `{}` calls `{}` with {:?}, but its definition uses {:?}",
                        function.0, minclif::wasm_export_name(&reloc.name).unwrap_or(&reloc.name), sig_dec(reloc.addend), sig_dec(signature)));
                }
            }
        }
    }
    Ok(())
}

fn scalar_type(ty: ValType) -> Result<u8> {
    match ty {
        ValType::I32 => Ok(T_I32),
        ValType::I64 => Ok(T_I64),
        ValType::F32 => Ok(T_F32),
        ValType::F64 => Ok(T_F64),
        ValType::V128 => Ok(T_V128),
        _ => Err(format!("unsupported native Wasm ABI type {ty}")),
    }
}

struct FunctionSymbol {
    name: String,
    index: u32,
    weak: bool,
    local: bool,
}

fn read_object(bytes: &[u8], archive: usize, member: u64) -> Result<Vec<(FuncDef, bool)>> {
    decoded(Validator::new().validate_all(bytes))?;
    let mut types = Vec::new();
    let mut imports = Vec::new();
    let mut type_indices = Vec::new();
    let mut bodies = Vec::new();
    let mut exports = Vec::new();
    let mut symbols = Vec::new();
    let mut relocs = Vec::new();
    let mut code_start = 0;
    let mut code_section = None;
    let mut relocation_section = None;
    let mut section_index = 0;
    for entry in Parser::new(0).parse_all(bytes) {
        let entry = decoded(entry)?;
        let current_section = section_index;
        section_index += u32::from(entry.as_section().is_some());
        match entry {
            Payload::Version { encoding: Encoding::Module, .. } | Payload::End(_) => {}
            Payload::TypeSection(section) => {
                for ty in section.into_iter_err_on_gc_types() {
                    let ty = decoded(ty)?;
                    let params = ty.params().iter().copied().map(scalar_type).collect::<Result<Vec<_>>>()?;
                    let results = ty.results().iter().copied().map(scalar_type).collect::<Result<Vec<_>>>()?;
                    types.push(sig_enc(&params, &results)?);
                }
            }
            Payload::ImportSection(section) => {
                for import in section.into_imports() {
                    let import = decoded(import)?;
                    if let TypeRef::Func(ty) = import.ty {
                        imports.push((import.module, import.name));
                        type_indices.push(ty);
                    }
                }
            }
            Payload::FunctionSection(section) => {
                for ty in section {
                    type_indices.push(decoded(ty)?);
                }
            }
            Payload::ExportSection(section) => {
                for export in section {
                    let export = decoded(export)?;
                    if export.kind != ExternalKind::Func {
                        return Err(format!("unsupported native Wasm export `{}`", export.name));
                    }
                    exports.push((export.index, export.name));
                }
            }
            Payload::CodeSectionStart { unchecked_range, .. } => {
                code_section = Some(current_section);
                code_start = unchecked_range.start;
            }
            Payload::CodeSectionEntry(body) => bodies.push(body),
            Payload::CustomSection(section) if section.name() == "linking" => {
                let KnownCustom::Linking(linking) = section.as_known() else {
                    return Err("invalid Wasm linking section".into());
                };
                for subsection in linking {
                    match decoded(subsection)? {
                        Linking::SymbolTable(table) => {
                            for symbol in table {
                                let symbol = if let SymbolInfo::Func { flags, index, name } = decoded(symbol)? {
                                    let local = flags.contains(SymbolFlags::BINDING_LOCAL);
                                    let name = if let Some(&(module, import)) = imports.get(index as usize) {
                                        if module == "env" { name.unwrap_or(import).to_owned() }
                                        else { minclif::wasm_import_symbol(module, import) }
                                    } else {
                                        let name = name.ok_or("function definition has no Wasm linker name")?;
                                        if local { format!("\0archive:{archive}:{member}:{name}") } else { name.to_owned() }
                                    };
                                    Some(FunctionSymbol { name, index, local, weak: flags.contains(SymbolFlags::BINDING_WEAK) })
                                } else {
                                    None
                                };
                                symbols.push(symbol);
                            }
                        }
                        Linking::InitFuncs(entries) if entries.count() > 0 => {
                            return Err("native Wasm constructors are unsupported".into());
                        }
                        _ => {}
                    }
                }
            }
            Payload::CustomSection(section) if section.name() == "reloc.CODE" => {
                let KnownCustom::Reloc(relocations) = section.as_known() else {
                    return Err("invalid native Wasm code relocations".into());
                };
                if relocation_section.replace(relocations.section_index()).is_some() {
                    return Err("duplicate native Wasm code relocation section".into());
                }
                for reloc in relocations.entries() {
                    relocs.push(decoded(reloc)?);
                }
            }
            Payload::CustomSection(_) => {}
            _ => return Err("unsupported section in native Wasm function object".into()),
        }
    }
    if relocation_section.is_some() && relocation_section != code_section {
        return Err("native Wasm code relocations name a different section".into());
    }

    let mut names: Vec<Option<&FunctionSymbol>> = vec![None; type_indices.len()];
    for symbol in symbols.iter().flatten() {
        let name = names.get_mut(symbol.index as usize).ok_or("invalid native Wasm symbol index")?;
        if name.is_none() || name.is_some_and(|previous| previous.local && !symbol.local) {
            *name = Some(symbol);
        }
    }
    let mut output = Vec::new();
    let mut linked_relocations = 0;
    relocs.sort_by_key(|reloc| reloc.offset);
    for (i, body) in bodies.into_iter().enumerate() {
        let i = imports.len() + i;
        let symbol = names[i].ok_or("native Wasm function has no linker symbol")?;
        let signature = types[type_indices[i] as usize];
        let range = body.range();
        let start = range.start.checked_sub(code_start).ok_or("invalid native Wasm function offset")?;
        let end = range.end - code_start;
        let records = &relocs[relocs.partition_point(|r| u64::from(r.offset) < start)
            ..relocs.partition_point(|r| u64::from(r.offset) < end)];
        let references = read_body_calls(&body, records, code_start, &symbols, &type_indices, &types)?;
        linked_relocations += references.len();
        let mut code = signature.to_le_bytes().to_vec();
        code.extend_from_slice(body.as_bytes());
        let mut exported = false;
        for (_, alias) in exports.iter().filter(|(index, _)| *index as usize == i) {
            if *alias == symbol.name {
                exported = true;
            } else {
                output.push((export_alias(alias, &symbol.name, signature), symbol.weak));
            }
        }
        output.push(((symbol.name.clone(), code, references, exported), symbol.weak));
    }
    if linked_relocations != relocs.len() {
        return Err("native Wasm code relocation is outside a function body".into());
    }
    Ok(output)
}

// Object code may only use resources whose indexes and address conventions this linker can preserve.
fn read_body_calls(
    body: &FunctionBody<'_>, records: &[RelocationEntry], code_start: u64,
    symbols: &[Option<FunctionSymbol>], type_indices: &[u32], types: &[i64],
) -> Result<Vec<Reloc>> {
    let range = body.range();
    let mut operators = decoded(body.get_operators_reader())?;
    let mut records = records.iter();
    let mut calls = Vec::new();
    while !operators.eof() {
        let position = operators.original_position();
        let opcode = body.as_bytes()[(position - range.start) as usize];
        match decoded(operators.read())? {
            Operator::Call { function_index } => {
                let reloc = records.next().ok_or("native Wasm call has no relocation")?;
                if reloc.ty != RelocationType::FunctionIndexLeb || u64::from(reloc.offset) != position + 1 - code_start
                    || operators.original_position() != position + 6
                {
                    return Err(format!("unsupported native Wasm call relocation at byte {position}"));
                }
                let symbol = symbols.get(reloc.index as usize).and_then(Option::as_ref).ok_or("call relocation does not name a function")?;
                if symbol.index != function_index {
                    return Err("native Wasm call and its relocation name different functions".into());
                }
                calls.push(Reloc {
                    offset: (position + 1 - range.start + 8) as u32,
                    name: symbol.name.clone(), kind: R_CALL,
                    addend: types[type_indices[function_index as usize] as usize],
                });
            }
            Operator::Block { blockty: BlockType::FuncType(_) } | Operator::Loop { blockty: BlockType::FuncType(_) }
            | Operator::If { blockty: BlockType::FuncType(_) } => return Err("native Wasm block uses an object-local signature".into()),
            _ if matches!(opcode, 0x00..=0x05 | 0x0b..=0x0f | 0x1a..=0x1b | 0x20..=0x22 | 0x41..=0xc4) => {}
            _ => return Err(format!("unsupported instruction in native Wasm function at byte {position}")),
        }
    }
    if let Some(reloc) = records.next() {
        return Err(format!("unsupported native Wasm relocation {:?} at offset {}", reloc.ty, reloc.offset));
    }
    Ok(calls)
}

fn export_alias(name: &str, target: &str, signature: i64) -> FuncDef {
    let (params, _) = sig_dec(signature);
    let mut asm = Asm { c: signature.to_le_bytes().to_vec() };
    asm.o(&[0]); // no locals
    for param in 0..params.len() {
        asm.get(param as u32);
    }
    asm.o(&[0x10]);
    let offset = asm.c.len();
    asm.o(&[0x80, 0x80, 0x80, 0x80, 0, 0x0b]);
    (name.to_owned(), asm.c, vec![Reloc { offset: offset as u32, name: target.to_owned(), kind: R_CALL, addend: signature }], true)
}
