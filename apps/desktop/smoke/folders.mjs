// The folder a test's app keeps everything in, removed when the test ends (SSH-411).
import { rm } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";

/** Removes `folder`, which the run that calls this made: never one it found, as other sessions run
 *  the smoke test at the same time. WebView2's processes hold their profile a while after the app
 *  has ended, so it is tried again for `ms`; one still held then is left, and `log` says which.
 *
 *  Node's own `maxRetries` does not do it (Node 24, on Windows): `rmSync` fails at once with
 *  EPERM, and `rm` counts the tries of each file and folder inside apart, so it goes on for
 *  minutes when something is never let go. */
export async function removeFolder(folder, log, ms = 20_000) {
  for (const deadline = Date.now() + ms; ; await sleep(200)) {
    try {
      return await rm(folder, { recursive: true, force: true });
    } catch (error) {
      if (Date.now() < deadline) continue;
      return log(`left ${folder}: ${error.code ?? error.message}`);
    }
  }
}
