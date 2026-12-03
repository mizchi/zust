// Run a zustc Wasm module under the same host as the browser playground.
import fs from "node:fs";
import { runModule } from "../../site/playground/runtime.mjs";

const [, , path, ...args] = process.argv;
if (!path) {
  console.error("usage: node tests/wasm/run.mjs <module.wasm> [args...]");
  process.exit(2);
}
const module = new WebAssembly.Module(fs.readFileSync(path));
process.exit(runModule(module, {
  args,
  write: (fd, bytes) => fs.writeSync(fd, bytes),
  diagnostics: (message) => console.error(message),
}));
