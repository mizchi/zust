//! A wasm-bindgen program for wasm32-unknown-unknown: functions and a type exported to JavaScript, and functions
//! imported from it. bench/incremental.py times its builds (cold, and after an edit of `fn main`).

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn log(s: &str);
    #[wasm_bindgen(js_namespace = Math)]
    fn random() -> f64;
}

/// A counter that JavaScript holds and steps
#[wasm_bindgen]
pub struct Counter {
    value: i64,
    step: i64,
    history: Vec<i64>,
}

#[wasm_bindgen]
impl Counter {
    #[wasm_bindgen(constructor)]
    pub fn new(step: i64) -> Counter {
        Counter { value: 0, step, history: Vec::new() }
    }

    pub fn tick(&mut self) -> i64 {
        self.value += self.step;
        self.history.push(self.value);
        self.value
    }

    #[wasm_bindgen(getter)]
    pub fn value(&self) -> i64 {
        self.value
    }

    pub fn history(&self) -> Vec<i64> {
        self.history.clone()
    }

    pub fn describe(&self) -> String {
        format!("counter at {} (step {}, {} ticks)", self.value, self.step, self.history.len())
    }
}

#[wasm_bindgen]
pub fn greet(name: &str) -> String {
    format!("hello, {name}")
}

#[wasm_bindgen]
pub fn fib(n: u32) -> u64 {
    let (mut a, mut b) = (0u64, 1u64);
    for _ in 0..n {
        let c = a.wrapping_add(b);
        a = b;
        b = c;
    }
    a
}

#[wasm_bindgen]
pub fn sum(values: &[f64]) -> f64 {
    values.iter().sum()
}

#[wasm_bindgen]
pub fn shout(words: Vec<String>) -> Vec<String> {
    words.into_iter().map(|w| w.to_uppercase()).collect()
}

#[wasm_bindgen]
pub fn checked_div(a: i32, b: i32) -> Result<i32, JsValue> {
    if b == 0 {
        Err(JsValue::from_str("division by zero"))
    } else {
        Ok(a / b)
    }
}

#[wasm_bindgen]
pub fn roll() -> u32 {
    (random() * 6.0) as u32 + 1
}

fn main() {
    let mut c = Counter::new(3);
    for _ in 0..4 {
        c.tick();
    }
    log(&c.describe());
    log(&greet("wasm"));
    log(&format!("fib(20) = {}", fib(20)));
}
