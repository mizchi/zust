import { check, complete, loadCompiler } from "./compiler.mjs";

let compiler;
self.onmessage = async ({ data: { id, kind, source, cursor } }) => {
  try {
    const instance = await (compiler ??= loadCompiler());
    const result = kind === "check" ? check(instance, source) : complete(instance, source, cursor);
    self.postMessage({ id, result });
  } catch (error) {
    compiler = undefined;
    self.postMessage({ id, error: error.message });
  }
};
