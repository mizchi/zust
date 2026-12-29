//! `Alias::<C>::from(x)` and `try_from`, where the alias is a projection of `C` whose bounds name `From` or `TryFrom` of
//! other types: the argument is the bound's, not a Self (elliptic-curve's `ProjectivePoint::<C>::from(affine)`)

#[derive(Clone, Copy)]
struct NonIdentity<P>(P);

trait Group {
    fn is_identity(&self) -> bool;
    fn double(&self) -> Self;
}

trait Arith {
    type Affine: Copy + From<NonIdentity<Self::Affine>>;
    type Projective: From<Self::Affine> + From<NonIdentity<Self::Projective>> + Into<Self::Affine> + Group + Copy;
}

trait Scalars {
    type Wide: Copy;
    type Narrow: TryFrom<Self::Wide> + TryFrom<u64>;
}

type Narrow<C> = <C as Scalars>::Narrow;

fn narrow<C: Scalars>(wide: C::Wide) -> Option<C::Narrow> {
    Narrow::<C>::try_from(wide).ok()
}

fn narrow_projection<C: Scalars>(wide: C::Wide) -> bool {
    <<C as Scalars>::Narrow>::try_from(wide).is_ok()
}

type Affine<C> = <C as Arith>::Affine;
type Projective<C> = <C as Arith>::Projective;

struct Key<C: Arith> {
    point: Affine<C>,
}

impl<C: Arith> Key<C> {
    fn from_affine(point: Affine<C>) -> Option<Self> {
        if Projective::<C>::from(point).is_identity() {
            None
        } else {
            Some(Self { point })
        }
    }

    fn twice(&self) -> Self {
        let projective = <Projective<C>>::from(self.point);
        Self {
            point: <<C as Arith>::Projective>::from(projective.double().into()).into(),
        }
    }
}

struct Curve;
#[derive(Clone, Copy)]
struct Point(u32);
#[derive(Clone, Copy)]
struct Wide(u32, u32);

impl From<NonIdentity<Point>> for Point {
    fn from(p: NonIdentity<Point>) -> Point {
        p.0
    }
}
impl From<Point> for Wide {
    fn from(p: Point) -> Wide {
        Wide(p.0, 1)
    }
}
impl From<NonIdentity<Wide>> for Wide {
    fn from(p: NonIdentity<Wide>) -> Wide {
        p.0
    }
}
impl From<Wide> for Point {
    fn from(p: Wide) -> Point {
        Point(p.0 / p.1)
    }
}
impl Group for Wide {
    fn is_identity(&self) -> bool {
        self.0 == 0
    }
    fn double(&self) -> Wide {
        Wide(self.0 * 2, self.1)
    }
}
impl Arith for Curve {
    type Affine = Point;
    type Projective = Wide;
}

impl Scalars for Curve {
    type Wide = u32;
    type Narrow = u8;
}

fn main() {
    println!("{:?} {:?}", narrow::<Curve>(7), narrow::<Curve>(700));
    println!("{} {}", narrow_projection::<Curve>(7), narrow_projection::<Curve>(700));
    println!("{}", Key::<Curve>::from_affine(Point(0)).is_none());
    let key = Key::<Curve>::from_affine(Point(3)).unwrap();
    println!("{}", key.point.0);
    println!("{}", key.twice().point.0);
}
