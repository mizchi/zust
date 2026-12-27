//! Reuse a completed native link for a pure immediate edit.
//!
//! The emitter determines each editable offset.
//! For an x86-64 ELF link we can translate those file offsets when the
//! entire input text section appears at one unambiguous location, unchanged
//! except for relocation fields. Linker relaxations and unsupported layouts
//! keep the relocatable object and go through the normal linker instead.

use object::{Object, ObjectSection};
use std::io::{Read, Write};
use std::path::Path;

type Elf<'a> = object::read::elf::ElfFile64<'a, object::LittleEndian>;
type Record = (u32, u32, u8, u8);

pub(super) fn linked(path: &Path, obj: &[u8], records: &mut [Record]) -> Option<Vec<u8>> {
    use object::elf::{
        R_X86_64_32, R_X86_64_32S, R_X86_64_64, R_X86_64_GOTPCREL, R_X86_64_PC32, R_X86_64_PLT32,
    };
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > super::MAX_OBJECT as u64 {
        return None;
    }
    let mut image = Vec::with_capacity(metadata.len() as usize);
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    file.take(super::MAX_OBJECT as u64 + 1)
        .read_to_end(&mut image)
        .ok()?;
    if image.len() > super::MAX_OBJECT {
        return None;
    }
    let input = Elf::parse(obj).ok()?;
    let output = Elf::parse(image.as_slice()).ok()?;
    if input.kind() != object::ObjectKind::Relocatable
        || output.kind() != object::ObjectKind::Executable
        || input.architecture() != object::Architecture::X86_64
        || output.architecture() != object::Architecture::X86_64
        || output.section_by_name(".note.gnu.build-id").is_some()
    {
        return None;
    }
    let text = input.section_by_name(".text")?;
    let linked = output.section_by_name(".text")?;
    let code = text.data().ok()?;
    let (start, _) = text.file_range()?;
    let start = usize::try_from(start).ok()?;
    let mut fixups = Vec::new();
    for (offset, reloc) in text.relocations() {
        let object::RelocationFlags::Elf { r_type: kind } = reloc.flags() else {
            return None;
        };
        let width = match kind {
            R_X86_64_64 => 8,
            R_X86_64_PC32 | R_X86_64_PLT32 | R_X86_64_GOTPCREL | R_X86_64_32 | R_X86_64_32S => 4,
            _ => return None,
        };
        let at = usize::try_from(offset).ok()?;
        // A GOTPCREL load may also be relaxed to a direct address.
        // Exclude its opcode and ModR/M from the editable range.
        let begin = if kind == R_X86_64_GOTPCREL {
            at.checked_sub(2)?
        } else {
            at
        };
        fixups.push((begin, at.checked_add(width)?));
    }
    fixups.sort_unstable();
    let at = unique_text(code, linked.data().ok()?, &fixups)?;
    let image_start = usize::try_from(linked.file_range()?.0)
        .ok()?
        .checked_add(at)?;
    // Validate every site before changing any offsets. A failed proof
    // must leave the original object and its records available.
    for &(_, offset, _, _) in records.iter() {
        let rel = (offset as usize).checked_sub(start)?;
        let end = rel.checked_add(4)?;
        if end > code.len()
            || fixups
                .get(fixups.partition_point(|&(_, b)| b <= rel))
                .is_some_and(|&(a, _)| a < end)
        {
            return None;
        }
    }
    for (_, offset, _, _) in records {
        *offset = (image_start + (*offset as usize - start)) as u32;
    }
    Some(image)
}

fn unique_text(code: &[u8], linked: &[u8], fixups: &[(usize, usize)]) -> Option<usize> {
    let last = linked.len().checked_sub(code.len())?;
    let mut longest = 0..0;
    let mut cursor = 0;
    for &(a, b) in fixups {
        if a < cursor || b < a || b > code.len() {
            return None;
        }
        if a - cursor > longest.len() {
            longest = cursor..a;
        }
        cursor = b;
    }
    if code.len() - cursor > longest.len() {
        longest = cursor..code.len();
    }
    if longest.len() < 16 {
        return None;
    }
    // Reject even overlapping duplicates. Bound the search by the
    // space the linker added around our input section.
    let needle = &code[longest.clone()];
    let range = linked.get(longest.start..last + longest.end)?;
    let at = memchr::memmem::find(range, needle)?;
    if memchr::memmem::find(&range[at + 1..], needle).is_some() {
        return None;
    }
    let candidate = linked.get(at..at + code.len())?;
    let mut cursor = 0;
    for &(a, b) in fixups {
        if !crate::key::same_bytes(&code[cursor..a], &candidate[cursor..a]) {
            return None;
        }
        cursor = b;
    }
    crate::key::same_bytes(&code[cursor..], &candidate[cursor..]).then_some(at)
}

#[cfg(unix)]
pub(super) fn publish(output: &Path, image: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    match output.symlink_metadata() {
        Ok(m) if m.is_file() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(std::io::ErrorKind::InvalidInput.into()),
    }
    let dir = output.parent().unwrap_or_else(|| Path::new("."));
    let path = dir.join(format!(
        ".zust-link-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o777)
        .open(&path)?;
    let result = file.write_all(image);
    drop(file);
    let result = result.and_then(|_| std::fs::rename(&path, output));
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::unique_text;

    #[test]
    fn require_a_unique_complete_section_modulo_the_relocations() {
        let code = b"a long unchanged piece of native textxxxxand its end";
        let start = code.windows(4).position(|s| s == b"xxxx").unwrap();
        let fixups = [(start, start + 4)];
        let mut linked = b"prologue".to_vec();
        let offset = linked.len();
        linked.extend_from_slice(code);
        linked[offset + start..offset + start + 4].copy_from_slice(b"abcd");
        linked.extend_from_slice(b"tail");
        assert_eq!(unique_text(code, &linked, &fixups), Some(offset));
        assert_eq!(unique_text(code, &linked, &[]), None);
        assert_eq!(
            unique_text(code, &linked, &[(start, start + 4), (start + 2, start + 6)]),
            None
        );
        assert_eq!(unique_text(code, &linked, &[(1, usize::MAX)]), None);
        assert_eq!(
            unique_text(code, &linked[..offset + code.len() - 1], &fixups),
            None
        );
        linked[offset + code.len() - 1] ^= 1;
        assert_eq!(unique_text(code, &linked, &fixups), None);
        linked[offset + code.len() - 1] ^= 1;
        linked.extend_from_slice(code);
        assert_eq!(unique_text(code, &linked, &fixups), None);
    }
}
