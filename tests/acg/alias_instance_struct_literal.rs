// A struct literal through an alias without parameters to an instance of a generic struct (moxcms'
// `Vector3f { v: [..] }` with `type Vector3f = Vector3<f32>`), in a const fn and in a body, and as a pattern
#[derive(Clone, Copy, Debug)]
pub struct Vector3<T> { pub v: [T; 3] }
pub type Vector3f = Vector3<f32>;
pub type Vector3u = Vector3<u16>;
#[derive(Clone, Copy, Debug)]
pub struct Xyz { pub x: f32, pub y: f32, pub z: f32 }
pub const fn cone(w: Xyz) -> Vector3f {
    let c = Vector3f { v: [w.x, w.y, w.z] };
    c
}
fn main() {
    const C: Vector3f = cone(Xyz { x: 1.0, y: 2.0, z: 3.0 });
    let d = Vector3f { v: [4.0, 5.0, 6.0] };
    let u = Vector3u { v: [7, 8, 300] };
    let Vector3f { v } = d;
    println!("{:?} {:?} {:?} {}", C, d, u, v[0] + v[2]);
}
