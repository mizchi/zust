import monaco from "./monaco/editor.js";

const markerOwner = "zustc";
const kinds = monaco.languages.CompletionItemKind;
const completionKinds = {
  TypeAlias: kinds.TypeParameter,
  Union: kinds.Struct,
  Trait: kinds.Interface,
  Variant: kinds.EnumMember,
  Macro: kinds.Function,
  Const: kinds.Constant,
  Static: kinds.Constant,
};

let worker;
let nextId = 0;
const pending = new Map();

function disconnect(error) {
  worker?.terminate();
  worker = undefined;
  for (const id of pending.keys()) settle(id, error);
}

function settle(id, error, result) {
  const request = pending.get(id);
  if (!request) return;
  pending.delete(id);
  clearTimeout(request.timeout);
  if (error) request.reject(error);
  else request.resolve(result);
}

function request(kind, source, cursor) {
  if (!worker) {
    worker = new Worker(new URL("./editor-worker.mjs", import.meta.url), { type: "module" });
    worker.onmessage = ({ data: { id, error, result } }) => {
      settle(id, error && new Error(error), result);
    };
    worker.onerror = (event) => disconnect(new Error(event.message || "Editor worker failed"));
  }
  const id = ++nextId;
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => disconnect(new Error("Editor analysis timed out")), 30000);
    pending.set(id, { resolve, reject, timeout });
    worker.postMessage({ id, kind, source, cursor });
  });
}

function marker(model, { line, column, message }) {
  const lineNumber = Math.max(1, Math.min(line, model.getLineCount()));
  const characters = Array.from(model.getLineContent(lineNumber));
  const before = characters.slice(0, column - 1).join("").length;
  const position = { lineNumber, column: before + 1 };
  const wordAtPosition = model.getWordAtPosition(position);
  const word = wordAtPosition?.endColumn > position.column ? wordAtPosition : null;
  return {
    startLineNumber: lineNumber,
    endLineNumber: lineNumber,
    startColumn: word?.startColumn ?? position.column,
    endColumn: word?.endColumn ?? position.column + (characters[column - 1]?.length ?? 0),
    message,
    severity: monaco.MarkerSeverity.Error,
    source: markerOwner,
  };
}

export function createRustEditor(container, initialSource, status, run) {
  const model = monaco.editor.createModel(initialSource, "rust", monaco.Uri.parse("file:///main.rs"));
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const theme = () => dark.matches ? "vs-dark" : "vs";
  const editor = monaco.editor.create(container, {
    model,
    theme: theme(),
    ariaLabel: "main.rs Rust source",
    automaticLayout: true,
    fontFamily: getComputedStyle(container).fontFamily,
    fontSize: 14,
    tabSize: 4,
    padding: { top: 12, bottom: 12 },
    minimap: { enabled: false },
    scrollBeyondLastLine: false,
    wordWrap: "on",
    wordBasedSuggestions: "off",
    quickSuggestionsDelay: 100,
  });
  editor.addAction({
    id: "zust.run",
    label: "Run Rust",
    keybindings: [monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter],
    run,
  });
  dark.addEventListener("change", () => monaco.editor.setTheme(theme()));

  monaco.languages.registerCompletionItemProvider("rust", {
    triggerCharacters: [".", ":"],
    async provideCompletionItems(document, position, _context, token) {
      const version = document.getVersionId();
      const cursor = document.getOffsetAt(position);
      const word = document.getWordUntilPosition(position);
      const end = document.getWordAtPosition(position)?.endColumn ?? position.column;
      const range = new monaco.Range(position.lineNumber, word.startColumn, position.lineNumber, end);
      try {
        const { items, incomplete } = await request("complete", document.getValue(), cursor);
        if (token.isCancellationRequested || document.getVersionId() !== version) return { suggestions: [] };
        return {
          incomplete,
          suggestions: items.map(({ label, detail, kind }, i) => ({
            label, detail, insertText: label, range,
            kind: completionKinds[kind] ?? kinds[kind] ?? kinds.Text,
            sortText: String(i).padStart(4, "0"),
          })),
        };
      } catch {
        return { suggestions: [] };
      }
    },
  });

  let timer;
  function scheduleCheck() {
    clearTimeout(timer);
    monaco.editor.setModelMarkers(model, markerOwner, []);
    status.textContent = "Checking…";
    status.classList.remove("has-errors");
    const version = model.getVersionId();
    timer = setTimeout(async () => {
      try {
        const diagnostics = await request("check", model.getValue());
        if (model.getVersionId() !== version) return;
        const count = diagnostics.length;
        monaco.editor.setModelMarkers(model, markerOwner, diagnostics.map((d) => marker(model, d)));
        status.textContent = count ? `${count} ${count === 1 ? "error" : "errors"}` : "No errors";
        status.classList.toggle("has-errors", count > 0);
      } catch {
        if (model.getVersionId() === version) status.textContent = "Live check unavailable";
      }
    }, 250);
  }
  model.onDidChangeContent(scheduleCheck);
  scheduleCheck();
  return editor;
}
