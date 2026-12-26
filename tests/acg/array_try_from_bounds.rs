// std's TryFrom impls into arrays, boxed arrays and references to arrays: as bounds, and the conversions
fn bound_holds<S, X: TryFrom<S>>(what: &str) {
    println!("{what}: TryFrom");
}

fn main() {
    bound_holds::<Vec<String>, [String; 2]>("[String; 2] from Vec<String>");
    bound_holds::<&[i32], &[i32; 3]>("&[i32; 3] from &[i32]");
    bound_holds::<&mut [i32], &mut [i32; 3]>("&mut [i32; 3] from &mut [i32]");
    bound_holds::<Box<[i32]>, Box<[i32; 3]>>("Box<[i32; 3]> from Box<[i32]>");
    bound_holds::<Vec<i32>, Box<[i32; 3]>>("Box<[i32; 3]> from Vec<i32>");

    let a: [i32; 3] = vec![1, 2, 3].try_into().unwrap();
    println!("{:?}", a);
    let r: Result<[String; 3], Vec<String>> = vec![String::from("x"), String::from("y")].try_into();
    println!("{:?}", r);
    let s = [4, 5, 6];
    let sl: &[i32] = &s;
    let ra: &[i32; 3] = sl.try_into().unwrap();
    println!("{:?}", ra);
    let mut m = [7, 8];
    let ms: &mut [i32] = &mut m;
    let rm: &mut [i32; 2] = ms.try_into().unwrap();
    rm[0] = 70;
    println!("{:?}", m);
    let ba: Box<[i32; 2]> = vec![1, 2].into_boxed_slice().try_into().unwrap();
    println!("{:?}", ba);
    let bv: Result<Box<[i32; 2]>, Vec<i32>> = vec![9].try_into();
    println!("{:?}", bv);
}
