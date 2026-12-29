use std::convert::TryInto;

trait Section {
    type Word: Into<u64>;
    fn size(&self) -> Self::Word;

    fn qualified_size(&self) -> <Self as Section>::Word {
        self.size()
    }
}

struct Section32(u32);

impl Section for Section32 {
    type Word = u32;

    fn size(&self) -> Self::Word {
        self.0
    }
}

trait Header {
    type Word: Into<u64>;
    type Section: Section<Word = Self::Word>;

    fn section(&self) -> &Self::Section;

    fn first_section(&self) -> Result<Option<&Self::Section>, ()> {
        Ok(Some(self.section()))
    }

    fn count(&self) -> Result<Option<u32>, ()> {
        if let Some(section) = self.first_section()? {
            Ok(section.size().into().try_into().ok())
        } else {
            Ok(None)
        }
    }
}

struct Elf32(Section32);

impl Header for Elf32 {
    type Word = u32;
    type Section = Section32;

    fn section(&self) -> &Section32 {
        &self.0
    }
}

struct Section64(u64);

impl Section for Section64 {
    type Word = u64;

    fn size(&self) -> Self::Word {
        self.0
    }
}

fn count_section<S: Section>(section: &S) -> Option<u32> {
    section.size().into().try_into().ok()
}

fn count_qualified<S: Section>(section: &S) -> Option<u32> {
    section.qualified_size().into().try_into().ok()
}

fn main() {
    assert_eq!(Elf32(Section32(27)).count(), Ok(Some(27)));
    assert_eq!(count_section(&Section32(19)), Some(19));
    assert_eq!(count_qualified(&Section32(23)), Some(23));
    assert_eq!(count_qualified(&Section64(1u64 << 32)), None);
    assert_eq!(count_section(&Section64(1u64 << 32)), None);
}
