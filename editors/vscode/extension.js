// Starts `vanta lsp` for .va files: diagnostics, hover, completion,
// go to definition, outline and formatting.
const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function activate(context) {
    const config = vscode.workspace.getConfiguration("vanta");
    if (!config.get("languageServer.enabled", true)) {
        return;
    }
    const command = config.get("path", "vanta") || "vanta";
    client = new LanguageClient(
        "vanta",
        "Vanta",
        { command, args: ["lsp"] },
        { documentSelector: [{ scheme: "file", language: "vanta" }] }
    );
    client.start().catch((err) => {
        vscode.window.showWarningMessage(
            `Vanta: could not start \`${command} lsp\` (${err.message}). ` +
            "Install Vanta or set \"vanta.path\" in the settings."
        );
    });
    context.subscriptions.push({ dispose: () => client && client.stop() });

    context.subscriptions.push(
        vscode.commands.registerCommand("vanta.restartServer", async () => {
            if (client) {
                await client.restart();
            }
        })
    );
}

function deactivate() {
    return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
