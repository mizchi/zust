import { createRustEditor } from "./editor.mjs";

const source = document.querySelector("#source");
const example = document.querySelector("#example");
const run = document.querySelector("#run");
const stop = document.querySelector("#stop");
const status = document.querySelector("#status");
const stdout = document.querySelector("#stdout");
const stderr = document.querySelector("#stderr");
const examples = {
  hello: `fn main() {
    println!("Hello from zust!");
}`,
  collections: `fn main() {
    let mut squares = Vec::new();
    for n in 1..=5 {
        squares.push(n * n);
    }
    println!("{:?}", squares);
}`,
  error: `fn main() {
    let count: u32 = true;
    println!("{}", count);
}`,
};
const editor = createRustEditor(source, examples.hello, document.querySelector("#diagnostics"), runProgram);

let compiler;
let runner;
let timeout;

function finish(message, result = {}) {
  clearTimeout(timeout);
  runner?.terminate();
  runner = undefined;
  run.disabled = false;
  stop.disabled = true;
  status.textContent = message;
  stdout.textContent = result.stdout ?? "";
  stderr.textContent = result.stderr ?? "";
  stderr.hidden = !stderr.textContent;
}

function cancel(message) {
  if (!runner) {
    compiler?.terminate();
    compiler = undefined;
  }
  finish(message);
}

function runProgram() {
  if (run.disabled) return;
  run.disabled = true;
  stop.disabled = false;
  status.textContent = "Compiling…";
  stdout.textContent = "";
  stderr.textContent = "";
  stderr.hidden = true;
  compiler ??= new Worker(new URL("./compiler-worker.mjs", import.meta.url), { type: "module" });
  compiler.onerror = (event) => {
    compiler.terminate();
    compiler = undefined;
    finish("Compiler error", { stderr: event.message || "The compiler worker failed." });
  };
  compiler.onmessage = ({ data }) => {
    clearTimeout(timeout);
    if (!data.wasm) {
      finish("Compile error", { stderr: data.diagnostic });
      return;
    }
    status.textContent = "Running…";
    runner = new Worker(new URL("./run-worker.mjs", import.meta.url), { type: "module" });
    runner.onerror = (event) => finish("Runtime error", { stderr: event.message });
    runner.onmessage = ({ data: result }) => {
      finish(`Exit ${result.code} · ${Math.round(data.compileMs)} ms compile`, result);
    };
    runner.postMessage(data.wasm, [data.wasm]);
    timeout = setTimeout(() => cancel("Run timed out"), 5000);
  };
  compiler.postMessage(editor.getValue());
  timeout = setTimeout(() => cancel("Compile timed out"), 30000);
}

example.addEventListener("change", () => {
  if (example.value) {
    editor.setValue(examples[example.value]);
    editor.focus();
  }
  example.value = "";
});
run.addEventListener("click", runProgram);
stop.addEventListener("click", () => cancel("Stopped"));
document.addEventListener("keydown", (event) => {
  if (source.contains(event.target)) return;
  if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
    event.preventDefault();
    runProgram();
  }
});
