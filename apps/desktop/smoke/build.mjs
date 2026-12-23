// Builds the app the smoke test drives (SSH-26): a debug build with its page inside and no
// installer, `npx tauri build --debug --no-bundle`. On Windows the main window also gets
// WebView2's debugging port in its own configuration (`additionalBrowserArgs`, with Tauri's
// default switches kept): the runners' WebView2 ignores WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
// and the per-app policy, so the port must come from the app itself. Only this build has it.
// With it go the switches that keep a window drawing, with its timers running, when Chromium sees
// it as hidden: the tests keep the windows off the screen (smoke/offscreen.mjs, SSH-326).
// Then the command line `spelaionssh`, a debug build beside the app's, for the agents' step.
//
//   node smoke/build.mjs        (SMOKE_CDP_PORT, default 9555, as smoke/run.mjs reads it)
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const desktop = resolve(import.meta.dirname, "..");
const args = ["tauri", "build", "--debug", "--no-bundle"];
if (process.platform === "win32") {
  const port = Number(process.env.SMOKE_CDP_PORT ?? 9555);
  const conf = JSON.parse(readFileSync(join(desktop, "src-tauri", "tauri.conf.json"), "utf8"));
  // Tauri's own default for this field, which setting it replaces.
  const defaults = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
  // One list of features: Chromium takes only the last `--disable-features` of a command line.
  const drawing =
    ",CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling";
  const windows = conf.app.windows.map((window) => ({
    ...window,
    additionalBrowserArgs: `${window.additionalBrowserArgs ?? defaults}${drawing} --remote-debugging-port=${port}`,
  }));
  const file = join(mkdtempSync(join(tmpdir(), "spelaion-smoke-build-")), "smoke.conf.json");
  writeFileSync(file, JSON.stringify({ app: { windows } }));
  args.push("--config", file);
  console.log(`the smoke build's windows open WebView2's debugging port ${port}`);
}
const built = spawnSync("npx", args, { cwd: desktop, stdio: "inherit", shell: process.platform === "win32" });
if (built.status !== 0) process.exit(built.status ?? 1);
// The command line too: its `spelaionssh mcp` proposes connections as an agent (SSH-276).
const cli = spawnSync("cargo", ["build", "-p", "spelaionssh-cli"], { cwd: desktop, stdio: "inherit" });
process.exit(cli.status ?? 1);
