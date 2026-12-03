import { compile } from "./compiler.mjs";

let compiler;
self.onmessage = async ({ data: source }) => {
  try {
    if (!compiler) {
      const response = await fetch(new URL("./zustc.wasm", import.meta.url));
      if (!response.ok) throw new Error(`Could not load zustc (HTTP ${response.status}).`);
      const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
      compiler = instance;
    }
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
