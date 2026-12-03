import { runModule } from "./runtime.mjs";

self.onmessage = ({ data: wasm }) => {
  const streams = { 1: "", 2: "" };
  const decoders = { 1: new TextDecoder(), 2: new TextDecoder() };
  try {
    const module = new WebAssembly.Module(wasm);
    const code = runModule(module, {
      maxOutput: 64 * 1024,
      write(fd, bytes) {
        streams[fd] += decoders[fd].decode(bytes, { stream: true });
      },
      diagnostics(message) {
        streams[2] += `${message}\n`;
      },
    });
    self.postMessage({
      code,
      stdout: streams[1] + decoders[1].decode(),
      stderr: streams[2] + decoders[2].decode(),
    });
  } catch (error) {
    self.postMessage({ code: 1, stdout: streams[1], stderr: streams[2] + error.message });
  }
};
