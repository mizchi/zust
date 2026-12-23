// Runs `zsc lsp` for .zsc files
const { commands, window, workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;
// (one start or stop at a time: two at once could leave a server nobody stops)
let last = Promise.resolve();
const inTurn = (f) => (last = last.then(f, f));

async function start() {
  const c = workspace.getConfiguration("zustscript");
  const command = c.get("zscPath") || "zsc";
  const zustc = c.get("zustcPath");
  client = new LanguageClient("zustscript", "zustscript", { command, args: zustc ? ["lsp", "--zustc", zustc] : ["lsp"] }, {
    documentSelector: [{ language: "zustscript" }],
  });
  try {
    await client.start();
  } catch (e) {
    client = undefined;
    window.showErrorMessage(`zustscript: \`${command} lsp\` did not start (setting: zustscript.zscPath). ${e.message ?? e}`);
  }
}

async function stop() {
  const c = client;
  client = undefined;
  await c?.stop();
}

exports.activate = async (context) => {
  context.subscriptions.push(commands.registerCommand("zustscript.restart", () => inTurn(async () => {
    await stop();
    await start();
  })));
  await inTurn(start);
};
exports.deactivate = () => inTurn(stop);
