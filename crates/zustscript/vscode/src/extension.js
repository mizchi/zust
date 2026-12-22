// Runs `zsc lsp` for .zsc files
const { commands, window, workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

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
  context.subscriptions.push(commands.registerCommand("zustscript.restart", async () => {
    await stop();
    await start();
  }));
  await start();
};
exports.deactivate = stop;
