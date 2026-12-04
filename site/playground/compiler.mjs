const encoder = new TextEncoder();
const decoder = new TextDecoder();

function call(compiler, source, operation, ...args) {
  const x = compiler.exports;
  const bytes = encoder.encode(source);
  const ptr = x.input(bytes.length);
  new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
  const size = x[operation](...args);
  const result = new Uint8Array(x.memory.buffer, x.output(), Math.abs(size));
  return size < 0 ? { diagnostic: decoder.decode(result) } : { bytes: result };
}

export function compile(compiler, source) {
  const result = call(compiler, source, "compile");
  return result.bytes ? { wasm: result.bytes.slice().buffer } : result;
}

export function check(compiler, source) {
  const result = call(compiler, source, "check");
  if (!result.bytes) throw new Error(result.diagnostic);
  return JSON.parse(decoder.decode(result.bytes));
}

export function complete(compiler, source, cursor) {
  const offset = encoder.encode(source.slice(0, cursor)).length;
  const result = call(compiler, source, "complete", offset);
  if (!result.bytes) throw new Error(result.diagnostic);
  return JSON.parse(decoder.decode(result.bytes));
}

export async function loadCompiler() {
  const response = await fetch(new URL("./zustc.wasm", import.meta.url));
  if (!response.ok) throw new Error(`Could not load zustc (HTTP ${response.status}).`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
  return instance;
}
