use core::arch::x86_64::{__m128i, _mm_set1_epi32};

trait LaneCount {
    const LANES: usize;
}

impl LaneCount for __m128i {
    const LANES: usize = 4;
}

macro_rules! storage {
    ($field:ty) => {
        #[repr(C)]
        union Storage {
            lanes: [i32; 4],
            vector: $field,
        }

        impl LaneCount for Storage
        where
            $field: LaneCount,
        {
            const LANES: usize = <$field as LaneCount>::LANES;
        }
    };
}

storage!(__m128i);

fn main() {
    let value = Storage { vector: unsafe { _mm_set1_epi32(17) } };
    println!("{} {:?}", Storage::LANES, unsafe { value.lanes });
}
