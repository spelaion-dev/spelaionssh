// Regenerates the app's icons from their SVG source, src-tauri/icons/icon.svg (a copy of the
// brand's `logos/spelaionssh-light.svg`): `npm run icons`. See "App icon" in
// docs/ui-guidelines.md. Commit the result: nothing regenerates the icons when the app is built.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

const desktop = resolve(import.meta.dirname, "..");
const icons = join(desktop, "src-tauri/icons");
const cli = join(dirname(createRequire(import.meta.url).resolve("@tauri-apps/cli/package.json")), "tauri.js");

const work = mkdtempSync(join(tmpdir(), "spelaionssh-icons-"));
try {
  execFileSync(process.execPath, [cli, "icon", join(icons, "icon.svg"), "--output", work], {
    cwd: desktop,
    stdio: ["ignore", "ignore", "inherit"],
  });
  // The files only: `tauri icon` also writes Android and iOS folders, and the app ships neither.
  for (const entry of readdirSync(work, { withFileTypes: true })) {
    if (entry.isFile()) copyFileSync(join(work, entry.name), join(icons, entry.name));
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
