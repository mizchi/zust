export function compile(compiler, source) {
  const x = compiler.exports;
  const bytes = new TextEncoder().encode(source);
  const ptr = x.input(bytes.length);
  new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
  const size = x.compile();
  const result = new Uint8Array(x.memory.buffer, x.output(), Math.abs(size)).slice();
  return size < 0 ? { diagnostic: new TextDecoder().decode(result) } : { wasm: result.buffer };
}
