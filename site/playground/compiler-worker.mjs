import { compile, loadCompiler } from "./compiler.mjs";

let compiler;
self.onmessage = async ({ data: source }) => {
  try {
    compiler ??= await loadCompiler();
    const start = performance.now();
    const result = compile(compiler, source);
    const compileMs = performance.now() - start;
    if (result.wasm) {
      self.postMessage({ wasm: result.wasm, compileMs }, [result.wasm]);
    } else {
      self.postMessage(result);
    }
  } catch (error) {
    compiler = undefined;
    self.postMessage({ diagnostic: error.message });
  }
};
