// `x.into()` of an associated type is what its declaration's `Into<u64>` says, whatever the instance's type is: with
// two modules' traits of one name (object's `elf::FileHeader` and `xcoff::FileHeader`), through a supertrait, and
// through `unwrap`.
pub trait Endian: Copy {}

#[derive(Clone, Copy)]
pub struct Little;
impl Endian for Little {}

pub mod elf {
    use super::Endian;

    pub trait FileHeader {
        type Word: Into<u64> + Default + Copy;
        type Endian: Endian;
        type SectionHeader: SectionHeader<Elf = Self, Endian = Self::Endian, Word = Self::Word>;

        fn sections(&self) -> &[Self::SectionHeader];
        fn section_0<R: Copy>(&self, _endian: Self::Endian, _data: R) -> Result<Option<&Self::SectionHeader>, String> {
            Ok(self.sections().first())
        }
        fn shnum<R: Copy>(&self, endian: Self::Endian, data: R) -> Result<usize, String> {
            if let Some(section_0) = self.section_0(endian, data)? {
                section_0.sh_size(endian).into().try_into().ok().ok_or("too large".to_string())
            } else {
                Ok(0)
            }
        }
        fn bits(&self, endian: Self::Endian) -> u32 {
            let section_0 = self.section_0(endian, ()).unwrap();
            section_0.map_or(0, |_| self.section_0(endian, ()).unwrap().unwrap().sh_size(endian).into().count_ones())
        }
    }

    pub trait SectionHeader {
        type Elf: FileHeader<SectionHeader = Self, Endian = Self::Endian, Word = Self::Word>;
        type Word: Into<u64>;
        type Endian: Endian;
        fn sh_size(&self, endian: Self::Endian) -> Self::Word;
    }
}

pub mod xcoff {
    pub trait FileHeader {
        type Word: Into<i64>;
        type SectionHeader: SectionHeader<Word = Self::Word>;
        fn section(&self) -> &Self::SectionHeader;
        fn size(&self) -> i64 {
            self.section().s_size().into().abs()
        }
    }

    pub trait SectionHeader {
        type Word: Into<i64>;
        fn s_size(&self) -> Self::Word;
    }
}

struct Section<W>(W);
struct File<W>(Vec<Section<W>>);

macro_rules! elf {
    ($($word:ty)*) => { $(
        impl elf::SectionHeader for Section<$word> {
            type Elf = File<$word>;
            type Word = $word;
            type Endian = Little;
            fn sh_size(&self, _: Little) -> $word { self.0 }
        }
        impl elf::FileHeader for File<$word> {
            type Word = $word;
            type Endian = Little;
            type SectionHeader = Section<$word>;
            fn sections(&self) -> &[Section<$word>] { &self.0 }
        }
    )* };
}
elf!(u32 u64);

impl xcoff::SectionHeader for Section<i16> {
    type Word = i16;
    fn s_size(&self) -> i16 { self.0 }
}
impl xcoff::FileHeader for File<i16> {
    type Word = i16;
    type SectionHeader = Section<i16>;
    fn section(&self) -> &Section<i16> { &self.0[0] }
}

trait Sized64 {
    type Word: Into<u64>;
    fn size(&self) -> Self::Word;
}
trait Named: Sized64 {
    fn small(&self) -> Option<u8> {
        self.size().into().try_into().ok()
    }
}
impl Sized64 for u16 {
    type Word = u16;
    fn size(&self) -> u16 { *self }
}
impl Named for u16 {}

fn square<T: Named>(t: T) -> u64 {
    t.size().into().pow(2)
}

fn main() {
    use elf::FileHeader as _;
    use xcoff::FileHeader as _;
    println!("{:?} {:?}", File(vec![Section(5u32)]).shnum(Little, 1), File(vec![Section(7u64)]).shnum(Little, ""));
    println!("{:?} {}", File::<u64>(vec![]).shnum(Little, 'c'), File(vec![Section(7u32)]).bits(Little));
    println!("{}", File(vec![Section(-9i16)]).size());
    println!("{:?} {:?} {}", 200u16.small(), 300u16.small(), square(300u16));
}
