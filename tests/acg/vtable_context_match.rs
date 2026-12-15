struct Common { alerts: u8 }
struct Context<'a, D> { common: &'a mut Common, data: &'a mut D, pending: Option<&'a mut Vec<u8>> }
struct Message<'a>(&'a [u8]);
enum Error { Unexpected { code: u8 }, UnexpectedMessage { code: u8 }, Other }
trait State<D>: Send + Sync {
    fn handle<'m>(self: Box<Self>, context: &mut Context<'_, D>, message: Message<'m>) -> Result<Box<dyn State<D> + 'm>, Error>
    where Self: 'm;
    fn into_owned(self: Box<Self>) -> Box<dyn State<D> + 'static>;
}
struct Initial;
struct Next(Vec<u8>);
impl<D> State<D> for Initial {
    fn handle<'m>(self: Box<Self>, _: &mut Context<'_, D>, msg: Message<'m>) -> Result<Box<dyn State<D> + 'm>, Error> where Self: 'm {
        Ok(Box::new(Next(msg.0.to_vec())))
    }
    fn into_owned(self: Box<Self>) -> Box<dyn State<D> + 'static> { self }
}
impl<D> State<D> for Next {
    fn handle<'m>(self: Box<Self>, _: &mut Context<'_, D>, _: Message<'m>) -> Result<Box<dyn State<D> + 'm>, Error> where Self: 'm {
        if self.0.is_empty() { return Err(Error::Unexpected { code: 5 }); }
        Ok(self)
    }
    fn into_owned(self: Box<Self>) -> Box<dyn State<D> + 'static> { self }
}
impl Common {
    fn fatal(&mut self, error: Error) -> Error { self.alerts += 1; error }
    fn process<D>(&mut self, mut state: Box<dyn State<D> + 'static>, data: &mut D, pending: Option<&mut Vec<u8>>, msg: Message<'_>) -> Result<Box<dyn State<D> + 'static>, Error> {
        let mut cx = Context { common: self, data, pending };
        match state.handle(&mut cx, msg) {
            Ok(next) => { state = next.into_owned(); Ok(state) }
            Err(e @ Error::Unexpected { .. }) | Err(e @ Error::UnexpectedMessage { .. }) => Err(self.fatal(e)),
            Err(e) => Err(e),
        }
    }
}
fn main() {
    let mut common = Common { alerts: 0 };
    let mut data = 0u8;
    let state: Box<dyn State<u8>> = Box::new(Initial);
    let next = common.process(state, &mut data, None, Message(&[])).ok().unwrap();
    assert!(common.process(next, &mut data, None, Message(&[])).is_err());
    assert_eq!(common.alerts, 1);
}
