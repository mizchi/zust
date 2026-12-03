// Host for modules emitted by zustc. Only the explicit env functions are available.
export function runModule(module, { args = [], write, diagnostics, maxOutput = Infinity }) {
  class Exit {
    constructor(code) {
      this.code = code;
    }
  }
  class OutputLimit extends Error {}
  let memory;
  const bytes = () => new Uint8Array(memory.buffer);
  const view = () => new DataView(memory.buffer);
  const cstr = (p) => {
    const b = bytes();
    let e = Number(p);
    while (e < b.length && b[e] !== 0) e++;
    return new TextDecoder("latin1").decode(b.subarray(Number(p), e));
  };

  let outputSize = 0;
  const emit = (fd, data) => {
    if (data.length > maxOutput - outputSize) throw new OutputLimit();
    outputSize += data.length;
    write(fd, data);
  };
  const stdio = [];
  const flushStdio = () => {
    if (stdio.length === 0) return;
    const data = Uint8Array.from(stdio);
    stdio.length = 0;
    emit(1, data);
  };
  const files = new Map();
  let nextFd = 3;
  const cmdline = new TextEncoder().encode(["main", ...args].map((a) => a + "\0").join(""));

  // C's round: halfway cases away from zero
  const cround = (x) => (x < 0 ? -Math.round(-x) : Math.round(x));
  const unary = { sin: Math.sin, cos: Math.cos, tan: Math.tan, asin: Math.asin, acos: Math.acos, atan: Math.atan,
    sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh, asinh: Math.asinh, acosh: Math.acosh, atanh: Math.atanh,
    exp: Math.exp, exp2: (x) => 2 ** x, expm1: Math.expm1, log: Math.log, log2: Math.log2, log10: Math.log10,
    log1p: Math.log1p, cbrt: Math.cbrt, round: cround };
  const binary = { pow: Math.pow, atan2: Math.atan2, hypot: Math.hypot, fmod: (a, b) => a % b };
  const math = {};
  for (const [n, f] of Object.entries(unary)) {
    math[n] = f;
    math[n + "f"] = (x) => Math.fround(f(x));
  }
  for (const [n, f] of Object.entries(binary)) {
    math[n] = f;
    math[n + "f"] = (a, b) => Math.fround(f(a, b));
  }

  // strtod: the longest prefix that is a decimal float (or inf / nan); *end = after it
  const FLOAT = /^[ \t\n\r\f\v]*[+-]?(?:inf(?:inity)?|nan|(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)/i;
  const strtod = (s, end) => {
    const text = cstr(s);
    const m = FLOAT.exec(text);
    let len = 0;
    let v = 0;
    if (m) {
      len = m[0].length;
      const t = m[0].trim().toLowerCase();
      const neg = t.startsWith("-");
      const u = t.replace(/^[+-]/, "");
      v = u.startsWith("inf") ? Infinity : u === "nan" ? NaN : Number(u);
      if (neg) v = -v;
    }
    if (end !== 0n) view().setBigInt64(Number(end), s + BigInt(len), true);
    return v;
  };

  const env = {
    write(fd, p, n) {
      if (fd !== 1 && fd !== 2) return -1n;
      emit(fd, bytes().subarray(Number(p), Number(p + n)));
      return n;
    },
    open(p, flags, _mode) {
      if (cstr(p) === "/proc/self/cmdline" && (flags & 3) === 0) {
        const fd = nextFd++;
        files.set(fd, { data: cmdline, pos: 0 });
        return fd;
      }
      return -1;
    },
    read(fd, p, n) {
      const f = files.get(fd);
      if (!f) return -1n;
      const k = Math.min(Number(n), f.data.length - f.pos);
      bytes().set(f.data.subarray(f.pos, f.pos + k), Number(p));
      f.pos += k;
      return BigInt(k);
    },
    close(fd) {
      return files.delete(fd) ? 0 : -1;
    },
    exit(code) {
      throw new Exit(code);
    },
    _exit(code) {
      throw new Exit(code);
    },
    abort() {
      throw new Exit(134);
    },
    // (C stdio's buffer, as glibc keeps it for a stdout that is not a terminal: written at fflush and at exit)
    putchar(c) {
      if (stdio.length >= maxOutput - outputSize) flushStdio();
      if (outputSize >= maxOutput) throw new OutputLimit();
      stdio.push(c & 255);
      return c;
    },
    sigaction: () => 0,
    fflush() {
      flushStdio();
      return 0;
    },
    getenv: () => 0n,
    strtod,
    strtof: (s, end) => Math.fround(strtod(s, end)),
    memmem(h, hl, n, nl) {
      const b = bytes();
      const hay = b.subarray(Number(h), Number(h + hl));
      const needle = b.subarray(Number(n), Number(n + nl));
      if (!needle.length) return h;
      for (let k = hay.indexOf(needle[0]); k >= 0 && k <= hay.length - needle.length; k = hay.indexOf(needle[0], k + 1)) {
        if (needle.every((byte, offset) => hay[k + offset] === byte)) return h + BigInt(k);
      }
      return 0n;
    },
    ...math,
  };

  const missing = WebAssembly.Module.imports(module).filter((i) => i.module !== "env" || i.kind !== "function" || !Object.hasOwn(env, i.name));
  if (missing.length > 0) {
    diagnostics("sandbox: the module imports what this host does not give: " + missing.map((i) => `${i.module}.${i.name}`).join(", "));
    return 126;
  }
  const inst = new WebAssembly.Instance(module, { env });
  memory = inst.exports.memory;
  let code;
  try {
    code = inst.exports.main();
  } catch (e) {
    if (e instanceof OutputLimit) {
      diagnostics("Program exceeded the output limit.");
      return 125;
    } else if (e instanceof Exit) {
      code = e.code;
    } else if (e instanceof WebAssembly.RuntimeError) {
      const m = String(e.message);
      diagnostics(`wasm trap: ${m}`);
      code = /unreachable/.test(m) ? 101 : /memory access out of bounds/.test(m) ? 139 : 134;
    } else if (e instanceof RangeError) {
      diagnostics(`wasm: ${e.message}`);
      code = 134;
    } else {
      throw e;
    }
  }
  try {
    flushStdio();
  } catch (e) {
    if (!(e instanceof OutputLimit)) throw e;
    diagnostics("Program exceeded the output limit.");
    return 125;
  }
  return code;
}
