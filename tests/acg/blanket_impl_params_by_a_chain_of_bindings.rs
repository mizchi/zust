// A blanket impl whose parameters only a chain of bindings gives, with the generics in the other order
// (opentelemetry 0.33's `impl<S, T, P> ObjectSafeTracerProvider for P where T: Tracer<Span = S>, P:
// TracerProvider<Tracer = T>`): P's binding gives T, then T's gives S, at the coercion to the trait object in a
// generic fn and at a concrete type.
use std::sync::Arc;

trait Span {
    fn name(&self) -> String;
}
trait Tracer {
    type Span: Span;
    fn start(&self) -> Self::Span;
}
trait TracerProvider {
    type Tracer: Tracer;
    fn tracer(&self) -> Self::Tracer;
}

trait ObjectSafeTracer {
    fn start_boxed(&self) -> Box<dyn Span + Send + Sync>;
}
impl<S, T> ObjectSafeTracer for T
where
    S: Span + Send + Sync + 'static,
    T: Tracer<Span = S>,
{
    fn start_boxed(&self) -> Box<dyn Span + Send + Sync> {
        Box::new(self.start())
    }
}

trait ObjectSafeTracerProvider {
    fn boxed_tracer(&self) -> Box<dyn ObjectSafeTracer + Send + Sync>;
}
impl<S, T, P> ObjectSafeTracerProvider for P
where
    S: Span + Send + Sync + 'static,
    T: Tracer<Span = S> + Send + Sync + 'static,
    P: TracerProvider<Tracer = T>,
{
    fn boxed_tracer(&self) -> Box<dyn ObjectSafeTracer + Send + Sync> {
        Box::new(self.tracer())
    }
}

struct Global {
    provider: Arc<dyn ObjectSafeTracerProvider + Send + Sync>,
}
impl Global {
    fn new<P, T, S>(provider: P) -> Self
    where
        S: Span + Send + Sync + 'static,
        T: Tracer<Span = S> + Send + Sync + 'static,
        P: TracerProvider<Tracer = T> + Send + Sync + 'static,
    {
        Global { provider: Arc::new(provider) }
    }
}

struct MySpan(u32);
impl Span for MySpan {
    fn name(&self) -> String {
        format!("span{}", self.0)
    }
}
struct MyTracer(u32);
impl Tracer for MyTracer {
    type Span = MySpan;
    fn start(&self) -> MySpan {
        MySpan(self.0 + 1)
    }
}
struct MyProvider(u32);
impl TracerProvider for MyProvider {
    type Tracer = MyTracer;
    fn tracer(&self) -> MyTracer {
        MyTracer(self.0 * 2)
    }
}

fn main() {
    let g = Global::new(MyProvider(20));
    let t = g.provider.boxed_tracer();
    println!("{}", t.start_boxed().name());
    let direct: Box<dyn ObjectSafeTracerProvider> = Box::new(MyProvider(3));
    println!("{}", direct.boxed_tracer().start_boxed().name());
    println!("{}", MyProvider(5).boxed_tracer().start_boxed().name());
}
