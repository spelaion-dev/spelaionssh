// The user guide's screenshots (SSH-80), made from the real app, in both themes: every image
// `docs/guide/` names, and the website's picture of the window (`docs/website/ssh/`).
//
//   node smoke/guide-shots.mjs [light|dark ...]
//
// Like the smoke test it drives the smoke build (`npm run smoke:build`) over CDP, so it runs on
// Windows, against testing/docker (`docker compose up` there): its target for the sessions and
// its dockerhost for a host's containers. The app runs with a personal folder, a team folder
// and a WebView2 profile of its own, made up here, so nothing of the person's shows. The window
// is the app's default size, 1280×800.
//
// Variables (as the smoke test's):
//   SMOKE_APP        the built app (default: target/debug/spelaionssh-desktop[.exe])
//   SMOKE_CLI        the command line, whose `spelaionssh mcp` proposes connections as an agent
//                    (default: target/debug/spelaionssh[.exe], which `npm run smoke:build` builds)
//   SMOKE_CDP_PORT   WebView2's debugging port (default 9555)
//   SMOKE_PORT       testing/docker's target, on 127.0.0.1 (default 24222)
//   SMOKE_DOCKER     testing/docker's dockerhost (default 127.0.0.1:24250); without one the
//                    containers' picture is skipped, saying so
//   SMOKE_KEYS       testing/docker's generated keys (default testing/docker/keys; an
//                    environment of scripts/testenv.ps1 has its own)
//   SMOKE_KUBE       testing/docker's kubehost, a host with kubectl (default 127.0.0.1:24261,
//                    with `--profile kube`); without one the Kubernetes picture is skipped
//   SMOKE_SHOW_WINDOW  1 opens the window on the screen, to watch: by default it never shows there
//                    nor takes the focus (smoke/offscreen.mjs), and the pictures are the same
//   SHOTS_OUT        where the guide's images go (default docs/guide/images)
//   SHOTS_HOME       the folder the made-up configuration goes in, its folders replaced (default
//                    C:\spelaion-demo on Windows, /tmp/spelaion-demo elsewhere): a short path
//                    with no one's name in it, as the keys page shows it; the app and its
//                    command line run from a copy in its SpelaionSSH folder, whose path the MCP
//                    agents page shows
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { connect } from "node:net";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { proposeAsAnAgent } from "./agent.mjs";
import { cdp } from "./drivers.mjs";
import { removeFolder } from "./folders.mjs";
import { appEnv } from "./offscreen.mjs";
import { Page } from "./page.mjs";

const here = import.meta.dirname;
const root = resolve(here, "../../..");
const windows = process.platform === "win32";
const builtApp = process.env.SMOKE_APP ?? join(root, "target", "debug", windows ? "spelaionssh-desktop.exe" : "spelaionssh-desktop");
const builtCli = process.env.SMOKE_CLI ?? join(root, "target", "debug", windows ? "spelaionssh.exe" : "spelaionssh");
const cdpPort = Number(process.env.SMOKE_CDP_PORT ?? 9555);
const port = Number(process.env.SMOKE_PORT ?? 24222);
const [dockerHost, dockerPort] = (process.env.SMOKE_DOCKER ?? "127.0.0.1:24250").split(":");
const [kubeHost, kubePort] = (process.env.SMOKE_KUBE ?? "127.0.0.1:24261").split(":");
const out = resolve(process.env.SHOTS_OUT ?? join(root, "docs", "guide", "images"));
const website = join(root, "docs", "website", "ssh");
// testing/docker's generated keys: its own folder, or an environment's (scripts/testenv.ps1).
const keys = resolve(process.env.SMOKE_KEYS ?? join(root, "testing", "docker", "keys"));
const home = resolve(process.env.SHOTS_HOME ?? (windows ? "C:/spelaion-demo" : "/tmp/spelaion-demo"));
// The app and its command line run from a copy in the made-up folder: the MCP agents page shows
// the app's own path, which must not be the build's, with someone's name in it.
const programs = join(home, "SpelaionSSH");
rmSync(programs, { recursive: true, force: true });
mkdirSync(programs, { recursive: true });
const app = join(programs, basename(builtApp));
const cli = join(programs, basename(builtCli));
copyFileSync(builtApp, app);
copyFileSync(builtCli, cli);
const themes = process.argv.slice(2).length > 0 ? process.argv.slice(2) : ["light", "dark"];
const js = (value) => JSON.stringify(value);

const listening = (host, at) =>
  new Promise((done) => {
    const socket = connect({ host, port: Number(at) });
    const end = (answer) => {
      socket.destroy();
      done(answer);
    };
    socket.setTimeout(1000, () => end(false));
    socket.once("connect", () => end(true));
    socket.once("error", () => end(false));
  });

/** A personal folder and a team folder with a few servers, as a small team would have. `data` is the
 *  webview's own folder. */
function folders(theme, data) {
  const personal = join(home, "personal");
  const team = join(home, "ops-team");
  // The AI clients' files, whose paths the MCP agents page shows (SSH-300): none is there.
  const aiClients = join(home, "ana");
  for (const dir of [personal, team, aiClients, join(home, "keys")]) rmSync(dir, { recursive: true, force: true });
  const key = join(home, "keys", "id_ed25519");
  for (const dir of [join(personal, "ssh"), join(personal, "servers", "web"), join(personal, "servers", "databases"), data, join(team, ".spelaion", "servers"), join(home, "keys")]) {
    mkdirSync(dir, { recursive: true });
  }
  writeFileSync(
    join(personal, "ssh", "settings.toml"),
    `schema_version = 1\n\n[appearance]\nlanguage = "en"\ntheme = "${theme}"\n\n[terminal]\nrenderer = "dom"\n`,
  );
  const server = (name, env, host = "127.0.0.1", at = port) =>
    `schema_version = 1\nname = "${name}"\nhost = "${host}"\nport = ${at}\nuser = "spelaion"\n` +
    `auth = ["key"]\nidentity_file = '${key}'\n${env ? `env = "${env}"\n` : ""}`;
  copyFileSync(join(keys, "id_ed25519"), key);
  copyFileSync(join(keys, "id_ed25519.pub"), `${key}.pub`);
  writeFileSync(join(personal, "servers", "web", "web-01.toml"), server("web-01", "dev"));
  writeFileSync(join(personal, "servers", "web", "web-02.toml"), server("web-02", "test"));
  writeFileSync(join(personal, "servers", "databases", "db-prod.toml"), server("db-prod", "prod"));
  writeFileSync(join(personal, "servers", "new-host.toml"), server("new-host", null, "localhost"));
  writeFileSync(join(personal, "servers", "docker-host.toml"), server("docker-host", "dev", dockerHost, dockerPort));
  writeFileSync(join(personal, "servers", "kube-host.toml"), server("kube-host", "dev", kubeHost, kubePort));
  writeFileSync(join(team, ".spelaion", "servers", "bastion.toml"), server("bastion", "prod"));
  const hostKey = readFileSync(join(keys, "hostkeys", "target", "ssh_host_ed25519_key.pub"), "utf8").trim().split(/\s+/).slice(0, 2).join(" ");
  writeFileSync(join(personal, "known_hosts"), `[127.0.0.1]:${port} ${hostKey}\n`);
  // What agents may do on web-01, for the MCP agents page (SSH-261, SSH-299).
  writeFileSync(join(personal, "ssh", "agents.toml"), `schema_version = 1\n\n[[access]]\nserver = "web/web-01"\nrun_commands = true\nread_files = true\n`);
  return { personal, team, data, aiClients, teamFile: join(team, ".spelaion", "servers", "bastion.toml"), server };
}

async function shots(theme) {
  const log = (line) => console.log(`[${theme}] ${line}`);
  // The webview's own data is never shown, and a closing webview may still hold it a while.
  const data = mkdtempSync(join(tmpdir(), "spelaion-shots-"));
  try {
    await shotsWith(folders(theme, data), theme, log);
  } finally {
    await removeFolder(data, log);
  }
}

async function shotsWith(dirs, theme, log) {
  const env = { ...appEnv(process.env), SPELAION_USER_DIR: dirs.personal, WEBVIEW2_USER_DATA_FOLDER: dirs.data, SPELAION_MCP_CLIENTS_HOME: dirs.aiClients };
  const driver = await cdp({ app, env, port: cdpPort, log });
  const page = new Page(driver, log, out);
  const shot = async (name) => {
    await sleep(400);
    await page.shot(`${name}-${theme}`);
  };
  const key = (k, extra = "") => driver.evaluate(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: ${js(k)}, ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true ${extra} })), true)`);
  const row = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith(${js(name)}))`;
  const clickRow = async (name) => {
    await page.waitFor(`the row ${name}`, `!!${row(name)}`);
    await driver.evaluate(`(${row(name)}.click(), true)`);
  };
  const cancel = async () => {
    await driver.evaluate(`(document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true })), true)`);
    await page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  };
  try {
    await page.waitFor("the tree", `!!document.querySelector('[role=treeitem]')`);
    await clickRow("web");
    await clickRow("databases");
    // The team folder, trusted.
    await page.clickButton("Open team folder…", { label: true });
    await page.waitForDialog("Open team folder");
    await page.fill("Folder", dirs.team);
    await page.clickButton("Open folder");
    await page.waitFor("the team folder", `!!${row("ops-team")}`);
    await page.clickButton("Trust");
    await page.waitFor("the team folder trusted", `!(${row("ops-team")}?.textContent.includes('Not trusted'))`);

    // The connection editor, from the side panel's New connection (the title bar has none).
    await page.clickButton("New connection…", { label: true });
    await page.waitFor("the editor", `!!document.querySelector('dialog[open]')`);
    await page.fill("Name", "web-03");
    await page.fill("Host", "web-03.example.internal");
    // Its sections are tabs (SSH-269): the picture shows General, the tab it opens on.
    await shot("connections-editor");
    await cancel();

    // A server's key seen for the first time.
    await page.open("new-host");
    await page.waitForDialog("Trust this server's key?");
    await shot("routes-host-key-prompt");
    await page.clickButton("Cancel");
    await page.closeTab("new-host");

    // A session, its server's files beside it: the main window, and the website's picture.
    await page.open("web-01");
    await page.waitForStatus("Connected");
    await page.waitFor("the shell", `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => /[$#] *$/.test(r.textContent.trimEnd()))`);
    await page.typeInTerminal("clear; ls /etc | head -24");
    await clickRow("web-01");
    await shot("connections-main-window");
    // The files beside it, from the tab's menu.
    await driver.evaluate(`(() => { const t = document.querySelector('[role=tab][aria-selected=true]'); const b = t.getBoundingClientRect(); t.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 20, clientY: b.top + 10 })); return true; })()`);
    const files = await page.mark("Show files", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim().startsWith('Show files'))`);
    await driver.evaluate(`document.querySelector(${js(files)}).click()`);
    // testing/docker's home folder is empty: the top folder has something to show.
    // The explorer in sight: another tab's stays in the page, hidden.
    const bar = `[...document.querySelectorAll('.files-bar')].find((b) => b.offsetParent !== null)`;
    const where = `${bar}?.querySelector('.files-path').value`;
    // It starts at "/" and moves to the home folder once the server says where that is.
    await page.waitFor("the home folder", `(${where} ?? "/") !== "/"`);
    for (let up = 0; up < 4 && (await driver.evaluate(where)) !== "/"; up++) {
      const before = await driver.evaluate(where);
      await driver.evaluate(`(${bar}.querySelector('.icon-button').click(), true)`);
      await page.waitFor("the folder above", `${where} !== ${js(before)}`);
    }
    await page.waitFor("the server's files", `[...document.querySelectorAll('.files-row')].filter((r) => r.offsetParent !== null).length > 5`);
    await shot("files-explorer");
    copyFileSync(join(out, `files-explorer-${theme}.png`), join(website, `screenshot-${theme}.png`));

    // Panes: the files hidden again, then split to the right, the second pane a session of its own.
    await driver.evaluate(`(() => { const t = document.querySelector('[role=tab][aria-selected=true]'); const b = t.getBoundingClientRect(); t.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 20, clientY: b.top + 10 })); return true; })()`);
    const hide = await page.mark("Hide files", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim().startsWith('Hide files'))`);
    await driver.evaluate(`document.querySelector(${js(hide)}).click()`);
    await page.waitFor("the files hidden", `![...document.querySelectorAll('.files-bar')].some((b) => b.offsetParent !== null)`);
    await driver.evaluate(`(document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea').focus(), true)`);
    await driver.evaluate(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: '+', code: 'Equal', altKey: true, shiftKey: true, bubbles: true, cancelable: true })), true)`);
    await page.waitFor("two panes", `document.querySelectorAll('.tab-panel:not([hidden]) .pane').length === 2`);
    await sleep(1500);
    await shot("workspace-panes");

    // The palette, filtered.
    await key("P");
    await page.waitForDialog("Show all commands");
    const input = await page.mark("the palette's field", `document.querySelector('dialog[open] input')`);
    await driver.typeInto(input, "split");
    await shot("workspace-palette");
    await cancel();

    // A host's containers beside its session.
    if (await listening(dockerHost, dockerPort)) {
      await page.open("docker-host");
      await page.waitForDialog("Trust this server's key?");
      await page.clickButton("Trust and connect");
      await page.waitForStatus("Connected");
      await key("K");
      await page.waitFor("the containers", `[...document.querySelectorAll('.containers-row')].some((r) => r.textContent.includes('Running'))`);
      await shot("containers-panel");
    } else {
      log(`SKIPPED containers-panel: no host of containers answers at ${dockerHost}:${dockerPort} (SMOKE_DOCKER)`);
    }

    // A host's Kubernetes beside its session (SSH-262): the tree open at a namespace of several
    // workloads, one pod open into its two containers.
    if (await listening(kubeHost, kubePort)) {
      await page.open("kube-host");
      await page.waitForDialog("Trust this server's key?");
      await page.clickButton("Trust and connect");
      await page.waitForStatus("Connected");
      await key("P");
      await page.waitForDialog("Show all commands");
      const command = await page.mark(
        "the palette's Show or hide the server's Kubernetes",
        `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith("Show or hide the server's Kubernetes"))`,
      );
      await driver.evaluate(`(document.querySelector(${js(command)}).click(), true)`);
      const kubeRow = (level, name) =>
        `[...document.querySelectorAll('.pods-panel [role=treeitem][aria-level="${level}"]')].find((r) => r.querySelector('.connection-name')?.textContent.startsWith(${js(name)}))`;
      for (const [level, name] of [
        [1, "test"],
        [2, "spelaion-apps"],
        [3, "web-"],
      ]) {
        await page.waitFor(`the tree's ${name}`, `!!${kubeRow(level, name)}`);
        await driver.evaluate(`(${kubeRow(level, name)}.querySelector('.pods-chevron').click(), true)`);
        await page.waitFor(`${name} open`, `${kubeRow(level, name)}?.getAttribute('aria-expanded') === 'true'`);
      }
      await page.waitFor("the pod's containers", `!!${kubeRow(4, "sidecar")}`);
      await shot("kubernetes-tree");
    } else {
      log(`SKIPPED kubernetes-tree: no host with kubectl answers at ${kubeHost}:${kubePort} (SMOKE_KUBE)`);
    }

    // A change pulled into the team folder, under review.
    writeFileSync(dirs.teamFile, dirs.server("bastion", "prod", "bastion.example.internal", 22));
    await page.waitFor("the change to review", `${row("ops-team")}?.textContent.includes('Changes to review')`);
    await page.clickButton("Review changes…");
    await page.waitFor("the review", `(document.querySelector('dialog[open]')?.innerText ?? '').includes('bastion.example.internal')`);
    await shot("teams-review");
    await cancel();

    // Settings: Appearance, Keys and agents; then the MCP agents page.
    await driver.evaluate(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: ',', ctrlKey: true, bubbles: true, cancelable: true })), true)`);
    await page.waitFor("Settings", `!!document.querySelector('.settings-nav-item')`);
    const category = async (name) => {
      const item = await page.mark(name, `[...document.querySelectorAll('.settings-nav-item')].find((e) => e.textContent.trim() === ${js(name)})`);
      await driver.evaluate(`document.querySelector(${js(item)}).click()`);
    };
    await category("Appearance");
    await shot("settings");
    await category("Keys and agents");
    await sleep(800);
    await shot("routes-keys-page");
    await cancel();

    // The MCP agents page (SSH-299), in place of the side panel and the workspace: its
    // Configuration, then its Security.
    const section = async (name) => {
      const segment = await page.mark(name, `[...document.querySelectorAll('#agents-panel .page-sections [role=radio]')].find((b) => b.textContent.trim() === ${js(name)})`);
      await driver.evaluate(`(document.querySelector(${js(segment)}).click(), true)`);
      await page.waitFor(`the page's ${name}`, `document.querySelector(${js(segment)})?.getAttribute('aria-checked') === 'true' || undefined`);
    };
    await driver.evaluate(`(document.querySelector('.activity-button[aria-controls="agents-panel"]').click(), true)`);
    await page.waitFor("the MCP agents page", `!!document.querySelector('#agents-panel.full-page')`);
    await section("Configuration");
    await page.waitFor("the configuration", `!!document.querySelector('#agents-panel .mcp-code pre')`);
    await shot("agents-configuration");
    await section("Security");
    await page.waitFor("the servers", `!!document.querySelector('#agents-panel .mcp-access [data-server]')`);
    await shot("agents-page");
    // What holds for every agent fills the window: the servers, further down, have a picture too.
    await driver.evaluate(`(document.querySelector('#agents-panel .mcp-access').closest('.page-panel').scrollIntoView({ block: 'start' }), true)`);
    await shot("agents-servers");
    // Proposing turned on, for the review below (SSH-276).
    const propose = await page.mark("the switch to propose", `document.querySelector('#agents-panel label.agents-propose input[type=checkbox]')`);
    await driver.evaluate(`(document.querySelector(${js(propose)}).click(), true)`);
    await page.waitFor("proposing on", `document.querySelector(${js(propose)})?.checked || undefined`);

    // The page's Activity (SSH-261): a few calls, appended as `spelaionssh mcp` appends them.
    const { DatabaseSync } = await import("node:sqlite");
    const db = new DatabaseSync(join(dirs.personal, "ssh", "state.db"));
    db.exec("PRAGMA busy_timeout = 10000");
    const insert = db.prepare(
      "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome, message, session, duration_ms) VALUES (?, 'claude-code 2.1', ?, ?, ?, ?, ?, ?, 'guide', ?)",
    );
    const now = Date.now();
    for (const [ago, id, action, request, outcome, message, took] of [
      [52, null, "list_connections", "", "done", "6 connections", 4],
      [47, "web/web-01", "run_command", "uptime", "done", "exit 0", 386],
      [41, "web/web-01", "read_file", "/etc/nginx/nginx.conf", "done", "2.4 KB", 97],
      [30, "web/web-01", "run_command", "systemctl status nginx --no-pager", "done", "exit 0", 142],
      [18, "databases/db-prod", "run_command", "df -h", "refused", "db-prod is not visible to agents", 1],
      [9, "web/web-01", "write_file", "/etc/nginx/conf.d/cache.conf", "refused", "writing files is not turned on for web-01", 1],
      [2, "web/web-01", "run_command", "nginx -t", "done", "exit 0", 1240],
    ]) {
      insert.run(now - ago * 60_000, id === null ? null : "", id, action, request, outcome, message, took);
    }
    db.close();
    await section("Activity");
    await page.waitFor("the calls", `document.querySelectorAll('#agents-panel .mcp-call').length === 7`);
    await shot("agents-activity");

    // An agent's proposal of connections, under review (SSH-276).
    await proposeAsAnAgent({ cli, env, client: { name: "claude-code", version: "2.1" } }, [
      [
        { name: "app-01", host: "10.20.0.11", user: "deploy", env: "dev", folder: "app" },
        { name: "app-02", host: "10.20.0.12", user: "deploy", env: "test", folder: "app" },
        { name: "cache-01", host: "10.20.0.21", user: "deploy", env: "prod", folder: "cache" },
        { name: "web-01", host: "127.0.0.1", port, user: "deploy", env: "dev", folder: "web" },
        { name: "switch-core", host: "10.20.0.40", protocol: "telnet", port: 23, folder: "network" },
      ],
    ]);
    const proposal = await page.mark("the proposal", `document.querySelector('#agents-panel .agents-proposal button')`);
    await driver.evaluate(`(document.querySelector(${js(proposal)}).click(), true)`);
    await page.waitFor("the review", `document.querySelectorAll('dialog[open] .proposal-row').length === 5`);
    await shot("agents-review");
    await cancel();
  } catch (error) {
    // What the window showed when a step failed, beside the images.
    await page.shot(`failed-${theme}`).catch(() => {});
    throw error;
  } finally {
    await driver.quit().catch(() => {});
  }
}

mkdirSync(out, { recursive: true });
mkdirSync(website, { recursive: true });
for (const theme of themes) await shots(theme);
console.log(`the guide's images are in ${out}`);
