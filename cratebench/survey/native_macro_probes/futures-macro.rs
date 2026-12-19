fn main() {
    futures::executor::block_on(async {
        let (first, second) = futures::join!(async { 7 }, async { 11 });
        assert_eq!((first, second), (7, 11));
    });
}
