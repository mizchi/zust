// Loans that end where rustc ends them, in the shapes png, exr, zune-jpeg and rav1e have.

// The buffer a decoder borrowed moves into the result once the decoder is no longer used
mod input_moved_after_decoder {
    use std::io::Read;
    struct Cur<T> {
        inner: T,
        pos: usize,
    }
    impl<T: AsRef<[u8]>> Cur<T> {
        fn new(inner: T) -> Self {
            Cur { inner, pos: 0 }
        }
    }
    #[derive(Clone, Copy, Debug)]
    struct Opts {
        a: u32,
    }
    impl Opts {
        fn out(mut self, a: u32) -> Self {
            self.a = a;
            self
        }
    }
    struct Dec<T> {
        r: Cur<T>,
        o: Opts,
        buf: Vec<u8>,
        dims: Option<(usize, usize)>,
        f: Option<Box<dyn Fn(u8) -> u8 + Send>>,
    }
    impl<T: AsRef<[u8]>> Dec<T> {
        fn new_with(r: Cur<T>, o: Opts) -> Dec<T> {
            Dec {
                r,
                o,
                buf: vec![],
                dims: None,
                f: None,
            }
        }
        fn headers(&mut self) -> Result<(), String> {
            let b = self.r.inner.as_ref();
            if b.len() < 2 {
                return Err("short".into());
            }
            self.dims = Some((b[0] as usize, b[1] as usize));
            self.r.pos = 2;
            self.buf.push(1);
            Ok(())
        }
        fn dims(&self) -> Option<(usize, usize)> {
            self.dims
        }
        fn color(&self) -> Option<u32> {
            Some(self.o.a)
        }
        fn set(&mut self, o: Opts) {
            self.o = o;
        }
        fn opts(&self) -> &Opts {
            &self.o
        }
    }
    #[derive(Debug)]
    struct Out<R> {
        input: Vec<u8>,
        w: u16,
        h: u16,
        c: u32,
        p: std::marker::PhantomData<R>,
    }
    fn new<R: Read>(r: R) -> Result<Out<R>, String> {
        let mut input = Vec::new();
        let mut r = r;
        r.read_to_end(&mut input).map_err(|e| e.to_string())?;
        let options = Opts { a: 1 };
        let mut decoder = Dec::new_with(Cur::new(input.as_slice()), options);
        decoder.headers()?;
        let (w, h) = decoder.dims().unwrap();
        let w: u16 = w.try_into().unwrap();
        let h: u16 = h.try_into().unwrap();
        let c = decoder.color().expect("x");

        Ok(Out {
            input,
            w,
            h,
            c,
            p: std::marker::PhantomData,
        })
    }
    pub fn main() {
        println!(
            "{:?} {:?}",
            new(&[3u8, 4, 5][..]).map(|o| (o.input, o.w, o.h, o.c)),
            new(&[3u8][..]).map(|o| o.w)
        );
    }
}

// The same where the decoder's options are made from itself
mod options_from_the_decoder {
    use std::io::Read;
    struct Cur<T> {
        inner: T,
        pos: usize,
    }
    impl<T: AsRef<[u8]>> Cur<T> {
        fn new(inner: T) -> Self {
            Cur { inner, pos: 0 }
        }
    }
    #[derive(Clone, Copy, Debug)]
    struct Opts {
        a: u32,
    }
    impl Opts {
        fn out(mut self, a: u32) -> Self {
            self.a = a;
            self
        }
    }
    struct Dec<T> {
        r: T,
        o: Opts,
        buf: Vec<u8>,
        dims: Option<(usize, usize)>,
        f: Option<Box<dyn Fn(u8) -> u8 + Send>>,
    }
    impl<T: AsRef<[u8]>> Dec<T> {
        fn new_with(r: T, o: Opts) -> Dec<T> {
            Dec {
                r,
                o,
                buf: vec![],
                dims: None,
                f: None,
            }
        }
        fn headers(&mut self) -> Result<(), String> {
            let b = self.r.as_ref();
            if b.len() < 2 {
                return Err("short".into());
            }
            self.dims = Some((b[0] as usize, b[1] as usize));
            self.buf.push(1);
            Ok(())
        }
        fn dims(&self) -> Option<(usize, usize)> {
            self.dims
        }
        fn color(&self) -> Option<u32> {
            Some(self.o.a)
        }
        fn set(&mut self, o: Opts) {
            self.o = o;
        }
        fn opts(&self) -> &Opts {
            &self.o
        }
    }
    #[derive(Debug)]
    struct Out<R> {
        input: Vec<u8>,
        w: u16,
        h: u16,
        c: u32,
        p: std::marker::PhantomData<R>,
    }
    fn new<R: Read>(r: R) -> Result<Out<R>, String> {
        let mut input = Vec::new();
        let mut r = r;
        r.read_to_end(&mut input).map_err(|e| e.to_string())?;
        let options = Opts { a: 1 };
        let mut decoder = Dec::new_with(input.as_slice(), options);
        decoder.headers()?;
        let (w, h) = decoder.dims().unwrap();
        let w: u16 = w.try_into().unwrap();
        let h: u16 = h.try_into().unwrap();
        let c = decoder.color().expect("x");
        decoder.set({
            let q = match c {
                1 | 2 => c,
                _ => 3,
            };
            decoder.opts().out(q)
        });
        Ok(Out {
            input,
            w,
            h,
            c,
            p: std::marker::PhantomData,
        })
    }
    pub fn main() {
        println!(
            "{:?} {:?}",
            new(&[3u8, 4, 5][..]).map(|o| (o.input, o.w, o.h, o.c)),
            new(&[3u8][..]).map(|o| o.w)
        );
    }
}

// `if c { b } else { a }` of &mut parameters is a reborrow
mod reborrow_in_an_if {
    trait W {
        fn put(&mut self, b: u8);
    }
    struct V(Vec<u8>);
    impl W for V {
        fn put(&mut self, b: u8) {
            self.0.push(b);
        }
    }
    fn enc<X: W + ?Sized>(w: &mut X, b: u8) -> bool {
        w.put(b);
        b > 1
    }
    fn go<X: W>(a: &mut X, b: &mut X, mut c: bool) {
        c = enc(if c { b } else { a }, 1);
        enc(if c { b } else { a }, 2);
        b.put(3);
    }
    pub fn main() {
        let mut a = V(vec![]);
        let mut b = V(vec![]);
        go(&mut a, &mut b, true);
        go(&mut a, &mut b, false);
        println!("{:?} {:?}", a.0, b.0);
    }
}

// exr: a struct that keeps only the reader does not borrow the headers
mod holder_of_a_reader {
    struct Holder<L> {
        n: u32,
        l: L,
    }
    impl<L> Holder<L> {
        fn new(headers: &[u32], l: L) -> Option<Self> {
            Some(Holder {
                n: *headers.first()?,
                l,
            })
        }
    }
    trait Read<'s> {
        type Reader;
        fn reader(&'s self, k: u32) -> Option<Self::Reader>;
    }
    struct R(u8);
    impl<'s> Read<'s> for R {
        type Reader = &'s u8;
        fn reader(&'s self, _: u32) -> Option<&'s u8> {
            Some(&self.0)
        }
    }
    struct Chunks(Vec<u32>);
    impl Chunks {
        fn headers(&self) -> &[u32] {
            &self.0
        }
    }
    fn a(l: &R, c: Chunks) -> Option<u32> {
        let r = l.reader(1)?;
        let h = Holder::new(c.headers(), r)?;
        drop(c);
        Some(h.n + *h.l as u32)
    }
    fn b(l: &R, c: Vec<u32>) -> Option<u32> {
        let r = l.reader(1)?;
        let h = Holder::new(&c, r)?;
        drop(c);
        Some(h.n + *h.l as u32)
    }
    fn c<L: for<'s> Read<'s>>(l: &L, c: Chunks) -> Option<u32> {
        let r = l.reader(1)?;
        let h = Holder::new(c.headers(), r)?;
        drop(c);
        let _l = &h.l;
        Some(h.n)
    }
    fn d<'s, L: Read<'s>>(l: &'s L, c: Chunks) -> Option<u32> {
        let h = Holder::new(c.headers(), l.reader(1)?)?;
        drop(c);
        let _l = &h.l;
        Some(h.n)
    }
    pub fn main() {
        println!("{:?}", a(&R(1), Chunks(vec![1])));
        println!("{:?}", b(&R(1), vec![1]));
        println!("{:?}", c(&R(1), Chunks(vec![1])));
        println!("{:?}", d(&R(1), Chunks(vec![1])));
    }
}

// The decoder's data moves into the reader
mod stream_over_a_slice {
    trait Bits {
        fn next(&mut self) -> u8;
        fn past(&self) -> bool;
    }
    struct St(u8);
    impl Bits for St {
        fn next(&mut self) -> u8 {
            self.0 += 1;
            self.0
        }
        fn past(&self) -> bool {
            self.0 > 4
        }
    }
    struct Ctx<'a, B: Bits> {
        stream: &'a mut B,
        tmp: &'a mut [i32; 4],
        scaled: Option<&'a mut Vec<u8>>,
    }
    struct Dec<T> {
        data: T,
        seen: usize,
    }
    enum Out<'a> {
        Pixels(&'a mut [u8]),
        Scaled(&'a mut Vec<u8>),
    }
    impl<T: AsRef<[u8]>> Dec<T> {
        fn width<const P: bool, B: Bits>(&mut self, c: &mut Ctx<'_, B>) -> Result<u8, String> {
            self.seen += self.data.as_ref().len();
            c.tmp[0] += 1;
            if let Some(s) = &mut c.scaled {
                s.push(1);
            }
            if P { Err("p".to_string()) } else { Ok(c.stream.next()) }
        }
        fn run<B: Bits>(&mut self, out: &mut Out<'_>) -> usize
        where
            B: Default,
        {
            let mut stream = B::default();
            let mut tmp = [0; 4];
            for i in 0..3 {
                if stream.past() {
                    return i;
                }
                let r = {
                    let mut ctx = Ctx {
                        stream: &mut stream,
                        tmp: &mut tmp,
                        scaled: match out {
                            Out::Scaled(s) => Some(&mut **s),
                            _ => None,
                        },
                    };
                    if i < 2 {
                        self.width::<false, B>(&mut ctx)
                    } else {
                        self.width::<true, B>(&mut ctx)
                    }
                };
                if let Out::Pixels(p) = out {
                    p[i] = 1;
                }
                if r.is_err() || stream.past() {
                    return i + 10;
                }
            }
            tmp[0] as usize
        }
    }
    impl Default for St {
        fn default() -> Self {
            St(0)
        }
    }
    pub fn main() {
        let v = vec![1, 2];
        let mut px = [0; 4];
        println!(
            "{}",
            Dec {
                data: v.as_slice(),
                seen: 0
            }
            .run::<St>(&mut Out::Pixels(&mut px))
        );
        println!("{}", Dec { data: v, seen: 0 }.run::<St>(&mut Out::Pixels(&mut px)));
    }
}

// rav1e: edges borrow the buffer, not the plane they are read from
mod edges_of_a_plane {
    trait Pixel: Copy + Default {}
    impl Pixel for u8 {}
    struct Region<'a, T: Pixel> {
        d: &'a [T],
    }
    struct RegionMut<'a, T: Pixel> {
        d: &'a mut [T],
    }
    impl<'a, T: Pixel> RegionMut<'a, T> {
        fn as_const(&self) -> Region<'_, T> {
            Region { d: self.d }
        }
    }
    struct Edge<'a, T: Pixel>(&'a [T]);
    struct Buf<T>([T; 4]);
    fn edges<'a, T: Pixel>(buf: &'a mut Buf<T>, dst: &Region<'_, T>, n: usize) -> Edge<'a, T> {
        buf.0[0] = dst.d[n];
        Edge(&buf.0[..n + 1])
    }
    struct State<'a, T: Pixel> {
        planes: [RegionMut<'a, T>; 1],
    }
    fn f<T: Pixel>(ts: &mut State<'_, T>) -> T {
        let mut edge_buf = Buf([T::default(); 4]);
        let edge_buf = {
            let rec = &ts.planes[0].as_const();
            edges(&mut edge_buf, rec, 0)
        };
        let rec = &mut ts.planes[0];
        rec.d[1] = edge_buf.0[0];
        edge_buf.0[0]
    }
    fn g<T: Pixel>(ts: &mut State<'_, T>) -> T {
        let mut edge_buf = Buf([T::default(); 4]);
        let edge_buf = edges(&mut edge_buf, &ts.planes[0].as_const(), 0);
        let rec = &mut ts.planes[0];
        rec.d[1] = edge_buf.0[0];
        edge_buf.0[0]
    }
    pub fn main() {
        let mut a = [7u8, 0];
        let mut s = State {
            planes: [RegionMut { d: &mut a }],
        };
        println!("{} {}", f(&mut s), g(&mut s));
        println!("{:?}", a);
    }
}

// exr: a recursive reader
mod recursion {
    use std::marker::PhantomData;
    #[derive(Copy, Clone, Debug, Default)]
    pub struct NoneMore;
    #[derive(Copy, Clone, Debug, Default)]
    pub struct Recursive<Inner, Value> {
        pub inner: Inner,
        pub value: Value,
    }
    pub trait IntoTuple<Tuple> {
        fn into_tuple(self) -> Tuple;
    }
    pub trait IntoNonRecursive {
        type NonRecursive;
        fn into_non_recursive(self) -> Self::NonRecursive;
    }
    impl<I: IntoNonRecursive> IntoTuple<I::NonRecursive> for I {
        fn into_tuple(self) -> <I as IntoNonRecursive>::NonRecursive {
            self.into_non_recursive()
        }
    }
    impl IntoNonRecursive for NoneMore {
        type NonRecursive = ();
        fn into_non_recursive(self) {}
    }
    impl<A> IntoNonRecursive for Recursive<NoneMore, A> {
        type NonRecursive = (A,);
        fn into_non_recursive(self) -> Self::NonRecursive {
            (self.value,)
        }
    }
    impl<A, B> IntoNonRecursive for Recursive<Recursive<NoneMore, A>, B> {
        type NonRecursive = (A, B);
        fn into_non_recursive(self) -> Self::NonRecursive {
            (self.inner.value, self.value)
        }
    }
    impl<A, B, C> IntoNonRecursive for Recursive<Recursive<Recursive<NoneMore, A>, B>, C> {
        type NonRecursive = (A, B, C);
        fn into_non_recursive(self) -> Self::NonRecursive {
            (self.inner.inner.value, self.inner.value, self.value)
        }
    }
    #[derive(Clone, Debug, Default)]
    pub struct Desc(u32);
    pub trait PixelReader {
        type Descs;
        fn descs(&self) -> Self::Descs;
        type Pixel: Copy + Default + 'static;
        fn pixel(&self, n: u8) -> Self::Pixel;
    }
    pub trait FromU8: Sized + Copy + Default + 'static {
        fn from_u8(n: u8) -> Self;
    }
    impl FromU8 for f32 {
        fn from_u8(n: u8) -> f32 {
            n as f32
        }
    }
    impl FromU8 for u32 {
        fn from_u8(n: u8) -> u32 {
            n as u32
        }
    }
    impl PixelReader for NoneMore {
        type Descs = NoneMore;
        fn descs(&self) -> NoneMore {
            NoneMore
        }
        type Pixel = NoneMore;
        fn pixel(&self, _: u8) -> NoneMore {
            NoneMore
        }
    }
    pub struct SampleReader<S>(u32, PhantomData<S>);
    pub struct OptReader<S>(Option<SampleReader<S>>, S);
    impl<I: PixelReader, S: FromU8> PixelReader for Recursive<I, SampleReader<S>> {
        type Descs = Recursive<I::Descs, Desc>;
        fn descs(&self) -> Self::Descs {
            Recursive {
                inner: self.inner.descs(),
                value: Desc(self.value.0),
            }
        }
        type Pixel = Recursive<I::Pixel, S>;
        fn pixel(&self, n: u8) -> Self::Pixel {
            Recursive {
                inner: self.inner.pixel(n + 1),
                value: S::from_u8(n),
            }
        }
    }
    impl<I: PixelReader, S: FromU8> PixelReader for Recursive<I, OptReader<S>> {
        type Descs = Recursive<I::Descs, Option<Desc>>;
        fn descs(&self) -> Self::Descs {
            Recursive {
                inner: self.inner.descs(),
                value: self.value.0.as_ref().map(|r| Desc(r.0)),
            }
        }
        type Pixel = Recursive<I::Pixel, S>;
        fn pixel(&self, n: u8) -> Self::Pixel {
            Recursive {
                inner: self.inner.pixel(n + 1),
                value: self.value.1,
            }
        }
    }
    pub trait ReadSpecific: Sized {
        type Reader: PixelReader;
        fn reader(&self, k: u32) -> Option<Self::Reader>;
        fn required<S>(self, k: u32) -> Required<Self, S> {
            Required(self, k, PhantomData)
        }
        fn optional<S>(self, k: u32, s: S) -> Optional<Self, S> {
            Optional(self, k, s)
        }
        fn collect_pixels<Pixel, Storage, Create, Set>(
            self,
            create: Create,
            set: Set,
        ) -> Collect<Self, Pixel, Storage, Create, Set>
        where
            <Self::Reader as PixelReader>::Pixel: IntoTuple<Pixel>,
            <Self::Reader as PixelReader>::Descs: IntoNonRecursive,
            Create: Fn(usize, &<<Self::Reader as PixelReader>::Descs as IntoNonRecursive>::NonRecursive) -> Storage,
            Set: Fn(&mut Storage, usize, Pixel),
        {
            Collect {
                read: self,
                create,
                set,
                px: PhantomData,
            }
        }
    }
    pub struct Required<R, S>(R, u32, PhantomData<S>);
    pub struct Optional<R, S>(R, u32, S);
    pub struct Collect<R, Pixel, Storage, Create, Set> {
        read: R,
        create: Create,
        set: Set,
        px: PhantomData<(Pixel, Storage)>,
    }
    impl ReadSpecific for NoneMore {
        type Reader = Self;
        fn reader(&self, _: u32) -> Option<Self> {
            Some(Self)
        }
    }
    impl<S: FromU8, R: ReadSpecific> ReadSpecific for Required<R, S> {
        type Reader = Recursive<R::Reader, SampleReader<S>>;
        fn reader(&self, k: u32) -> Option<Self::Reader> {
            Some(Recursive {
                inner: self.0.reader(k)?,
                value: SampleReader(self.1 + k, PhantomData),
            })
        }
    }
    impl<S: FromU8, R: ReadSpecific> ReadSpecific for Optional<R, S> {
        type Reader = Recursive<R::Reader, OptReader<S>>;
        fn reader(&self, k: u32) -> Option<Self::Reader> {
            Some(Recursive {
                inner: self.0.reader(k)?,
                value: OptReader(Some(SampleReader(self.1, PhantomData)), self.2),
            })
        }
    }
    pub trait ChannelsReader {
        type Channels;
        fn read(&mut self, n: u8);
        fn into_channels(self) -> Self::Channels;
    }
    pub trait ReadChannels<'s> {
        type Reader: ChannelsReader;
        fn channels_reader(&'s self, k: u32) -> Option<Self::Reader>;
        fn first(self) -> First<Self>
        where
            Self: Sized,
        {
            First(self)
        }
    }
    #[derive(Debug)]
    pub struct Channels<P, C> {
        pub channels: C,
        pub pixels: P,
    }
    pub struct SpecificReader<Storage, Set, R, Pixel> {
        set: Set,
        storage: Storage,
        reader: R,
        px: PhantomData<Pixel>,
    }
    impl<'s, R, Pixel, Storage, Create, Set: 's> ReadChannels<'s> for Collect<R, Pixel, Storage, Create, Set>
    where
        R: ReadSpecific,
        <R::Reader as PixelReader>::Pixel: IntoTuple<Pixel>,
        <R::Reader as PixelReader>::Descs: IntoNonRecursive,
        Create: Fn(usize, &<<R::Reader as PixelReader>::Descs as IntoNonRecursive>::NonRecursive) -> Storage,
        Set: Fn(&mut Storage, usize, Pixel),
    {
        type Reader = SpecificReader<Storage, &'s Set, R::Reader, Pixel>;
        fn channels_reader(&'s self, k: u32) -> Option<Self::Reader> {
            let reader = self.read.reader(k)?;
            let descs = reader.descs().into_non_recursive();
            let create = &self.create;
            let storage = create(4, &descs);
            Some(SpecificReader {
                set: &self.set,
                storage,
                reader,
                px: PhantomData,
            })
        }
    }
    impl<Storage, Set, R, Pixel> ChannelsReader for SpecificReader<Storage, Set, R, Pixel>
    where
        R: PixelReader,
        R::Pixel: IntoTuple<Pixel>,
        R::Descs: IntoNonRecursive,
        Set: Fn(&mut Storage, usize, Pixel),
    {
        type Channels = Channels<Storage, <R::Descs as IntoNonRecursive>::NonRecursive>;
        fn read(&mut self, n: u8) {
            let set = &self.set;
            set(&mut self.storage, n as usize % 4, self.reader.pixel(n).into_tuple());
        }
        fn into_channels(self) -> Self::Channels {
            Channels {
                channels: self.reader.descs().into_non_recursive(),
                pixels: self.storage,
            }
        }
    }
    pub struct First<C>(C);
    pub struct FirstReader<C>(C, u32);
    #[derive(Debug)]
    pub struct Layer<C> {
        pub channel_data: C,
        pub size: u32,
    }
    pub trait LayersReader {
        type Layers;
        fn read(&mut self, n: u8);
        fn into_layers(self) -> Self::Layers;
    }
    pub trait ReadLayers<'s> {
        type Layers;
        type Reader: LayersReader<Layers = Self::Layers>;
        fn layers_reader(&'s self, k: u32) -> Option<Self::Reader>;
        fn all(self) -> ReadImage<fn(f64), Self>
        where
            Self: Sized,
        {
            ReadImage {
                on_progress: ignore,
                layers: self,
            }
        }
    }
    fn ignore(_: f64) {}
    impl<'s, C: ReadChannels<'s>> ReadLayers<'s> for First<C> {
        type Layers = Layer<<C::Reader as ChannelsReader>::Channels>;
        type Reader = FirstReader<C::Reader>;
        fn layers_reader(&'s self, k: u32) -> Option<Self::Reader> {
            (k..k + 2)
                .filter_map(|k| self.0.channels_reader(k).and_then(|r| Some(FirstReader(r, k))))
                .next()
        }
    }
    impl<C: ChannelsReader> LayersReader for FirstReader<C> {
        type Layers = Layer<C::Channels>;
        fn read(&mut self, n: u8) {
            self.0.read(n);
        }
        fn into_layers(self) -> Self::Layers {
            Layer {
                channel_data: self.0.into_channels(),
                size: self.1,
            }
        }
    }
    #[derive(Debug)]
    pub struct Image<L> {
        pub layer_data: L,
    }
    pub struct ReadImage<F, L> {
        on_progress: F,
        layers: L,
    }
    struct ImageReader<L>(L);
    impl<L: LayersReader> ImageReader<L> {
        fn into_image(self) -> Image<L::Layers> {
            Image {
                layer_data: self.0.into_layers(),
            }
        }
    }
    impl<F: FnMut(f64), L> ReadImage<F, L> {
        pub fn from_chunks<Layers>(mut self, chunks: impl Iterator<Item = u8>) -> Option<Image<Layers>>
        where
            for<'s> L: ReadLayers<'s, Layers = Layers>,
        {
            let Self {
                ref mut on_progress,
                ref mut layers,
            } = self;
            let mut r = ImageReader(layers.layers_reader(1)?);
            for c in chunks {
                on_progress(c as f64);
                r.0.read(c);
            }
            Some(r.into_image())
        }
    }
    pub struct ReadBuilder;
    impl ReadBuilder {
        pub fn rgb_channels<R, G, A, Create, Set, Pixels>(
            self,
            create: Create,
            set: Set,
        ) -> Collect<Optional<Required<Required<NoneMore, R>, G>, A>, (R, G, A), Pixels, Create, Set>
        where
            R: FromU8,
            G: FromU8,
            A: FromU8,
            Create: Fn(usize, &(Desc, Desc, Option<Desc>)) -> Pixels,
            Set: Fn(&mut Pixels, usize, (R, G, A)),
        {
            NoneMore
                .required(1)
                .required(2)
                .optional(3, A::from_u8(1))
                .collect_pixels(create, set)
        }
    }
    pub fn main() {
        let k = 3;
        let image = ReadBuilder
            .rgb_channels(
                move |n, _channels| vec![0_f32; n * k],
                move |buffer, i, (r, g, a): (f32, f32, f32)| {
                    buffer[i * k..(i + 1) * k].copy_from_slice(&[r, g, a][0..k]);
                },
            )
            .first()
            .all()
            .from_chunks(vec![1, 2, 3].into_iter())
            .unwrap();
        println!("{:?}", image.layer_data.channel_data.pixels);
        println!("{:?}", image);
    }
}

fn main() {
    input_moved_after_decoder::main();
    options_from_the_decoder::main();
    reborrow_in_an_if::main();
    holder_of_a_reader::main();
    stream_over_a_slice::main();
    edges_of_a_plane::main();
    recursion::main();
}
