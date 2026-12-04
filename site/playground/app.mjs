import { createRustEditor } from "./editor.mjs";
import { examples } from "./examples.mjs";

const source = document.querySelector("#source");
const example = document.querySelector("#example");
const run = document.querySelector("#run");
const stop = document.querySelector("#stop");
const status = document.querySelector("#status");
const stdout = document.querySelector("#stdout");
const stderr = document.querySelector("#stderr");
const wasmArtifact = document.querySelector("#wasm-artifact");
const wasmSize = document.querySelector("#wasm-size");
const wasmDownload = document.querySelector("#wasm-download");
const wasmPreviewLabel = document.querySelector("#wasm-preview-label");
const wasmPreview = document.querySelector("#wasm-preview");
const editor = createRustEditor(source, examples[example.value], document.querySelector("#diagnostics"), runProgram);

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

function clearWasmArtifact() {
  const url = wasmDownload.getAttribute("href");
  if (url) URL.revokeObjectURL(url);
  wasmDownload.removeAttribute("href");
  wasmArtifact.hidden = true;
}

function showWasmArtifact(wasm) {
  const preview = new Uint8Array(wasm, 0, Math.min(256, wasm.byteLength));
  const lines = [];
  for (let offset = 0; offset < preview.length; offset += 16) {
    const address = offset.toString(16).padStart(4, "0");
    const hex = Array.from(preview.subarray(offset, offset + 16), byte => byte.toString(16).padStart(2, "0"));
    lines.push(`${address}  ${hex.join(" ")}`);
  }
  wasmSize.textContent = `${wasm.byteLength.toLocaleString()} bytes`;
  wasmPreviewLabel.textContent = preview.length < wasm.byteLength ? `Hex preview (first ${preview.length} bytes)` : "Hex preview";
  wasmPreview.textContent = lines.join("\n");
  // Capture the bytes before transferring the buffer to the execution worker.
  wasmDownload.href = URL.createObjectURL(new Blob([wasm], { type: "application/wasm" }));
  wasmArtifact.hidden = false;
}

function runProgram() {
  if (run.disabled) return;
  run.disabled = true;
  stop.disabled = false;
  status.textContent = "Compiling…";
  stdout.textContent = "";
  stderr.textContent = "";
  stderr.hidden = true;
  clearWasmArtifact();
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
    showWasmArtifact(data.wasm);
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
  editor.setValue(examples[example.value]);
  editor.focus();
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
