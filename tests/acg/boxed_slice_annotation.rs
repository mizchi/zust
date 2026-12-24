struct Samples<T>(Box<[T]>);

impl<T> Samples<T> {
    fn view(&self) {
        let slice: &[_] = &self.0;
        assert_eq!(std::mem::size_of_val(&slice), std::mem::size_of::<&[T]>());
    }
    fn view_mut(&mut self) {
        let slice: &mut [_] = &mut self.0;
        assert_eq!(std::mem::size_of_val(&slice), std::mem::size_of::<&mut [T]>());
    }
}

fn main() {
    let mut values = Samples(vec![3i32, 4].into_boxed_slice());
    values.view_mut();
    values.view();
    println!("{:?}", values.0);
}
