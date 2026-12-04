import * as monaco from "monaco-editor/editor/editor.api.js";
import "monaco-editor/languages/definitions/rust/register.js";
import "monaco-editor/editor/contrib/suggest/browser/suggestController.js";
import "monaco-editor/editor/contrib/hover/browser/hoverContribution.js";
import "monaco-editor/editor/contrib/gotoError/browser/gotoError.js";

globalThis.MonacoEnvironment = {
  getWorker() {
    return new Worker(new URL("./editor-worker.js", import.meta.url), { type: "module" });
  },
};

export default monaco;
