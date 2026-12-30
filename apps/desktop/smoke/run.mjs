// The smoke test of the real app (SSH-26): it starts the built app, adds a connection, accepts
// a host key, types a command, reads its output and closes, and on the way answers and
// cancels each question a session asks (SSH-22): an unknown server's key, a password, a key's
// passphrase; and checks that a changed key is a blocking error with no way to accept it. A
// running top moves to a new window and back with no reconnect, and a question opens in the
// window that asked (SSH-41); a moved tab takes what is typed however late the core's answer to its
// view comes (SSH-391). An input group across two windows types into both its members,
// each showing the marker, and one action leaves it (SSH-43). A folder of twelve servers and an
// unreachable one opens as a grid in one input group, the production one asking first, and the
// grid spreads into tabs and gathers back with its sessions (SSH-138). Each pane's status line
// names its connection on the left, cut first when short, with the state on the right (SSH-264).
// Then a team folder (SSH-84): opened, refused until trusted, trusted; its connection's host
// changed in the files while the app is open, the folder says so without a restart, the
// connection is refused, the change is reviewed (the legacy algorithms it turns on marked as
// weakening the connection) and accepted, and it connects. A snippet the team folder gets
// (ADR-031) is offered only once its review is accepted, then goes to the team server's session
// from the palette after its preview, and is offered no more once a pull changes it. And a newcomer's
// values (SSH-85): a team connection that names a user variable and a named secret asks for
// both in one dialog, a second that names the same asks nothing, and the secret is removed
// from the keychain in the settings (where the system has a keychain; elsewhere only the
// variable is asked, and the connection says it needs a keychain, naming its hop). And saving
// where the person chooses (SSH-88): a personal connection moved into the team folder is one new
// file there and needs no review; a team folder opened read-only is not offered as a place to
// save. The window draws its own title bar, with no menu bar (SSH-235). A pinned server (SSH-137) is at the top of the side panel and first in the palette,
// which opens it with the keyboard alone, its team folder's change reviewed first. A server's
// forward with `with_session` (SSH-174) listens once its session connects, and stops when the
// tab closes. And agents (SSH-64, SSH-232, SSH-299): the MCP agents page stands in place of the
// side panel and the workspace; its Configuration gives each client's configuration, and in its
// Security a server's capability, its containers' and a cluster's are written apart to the
// person's `ssh/agents.toml`; its Activity shows the audit. And a local shell (SSH-108): the
// system's own shell opens in a pane beside the remote session and in a tab, and answers. And a
// terminal's paths (SSH-58): the explorer beside it follows its shell's `cd` once the shell has the
// snippet the explorer shows, and a name selected in it opens in the explorer and downloads to the
// Downloads folder (a file of its own name, removed once it arrived; on Linux, a Downloads folder
// in the test's own folder). And "Add to my startup file" (SSH-279): on a login with no snippet,
// the explorer adds it to `~/.profile` over its file channel once confirmed, and a new shell's
// `cd` is followed. And a clean exit (SSH-263): `exit` in one pane of two closes that
// pane, the other still answering, and in the last pane closes its tab. And agents' proposals
// (SSH-276): turned on in the MCP agents page, two batches proposed through `spelaionssh mcp` are marked
// and listed; the review flags a duplicate and an inherited password, the destination moves, the
// ticked are added with their mark and no agent access, and the other proposal is refused. And
// approving agents' commands in the app (SSH-217, ADR-034): turned on for a server in the
// MCP agents page, a command an agent sends through `spelaionssh mcp` waits for the card, which takes no
// focus and has no default button; one approved runs and returns its output, one refused runs
// nothing; with dialogs open a call is answered by click and by keyboard, and by no key typed in
// them or in a terminal (SSH-351). And the tree's folders (SSH-304): made, given defaults, renamed, copied, moved and
// deleted, with agent access following a server and never given to a copy; and one server moved
// and deleted by the same rules (SSH-314); and what was just changed stays selected, however the
// tree's reads and the focus come (SSH-372). And what an earlier server left (SSH-319, ADR-040): a
// server added where agents had access starts without it and the tree says so, and what is left
// where there is no server is removed from the MCP agents page's Security.
//
//   node smoke/run.mjs [--list] [--from <step>] [--only <step>]... [--skip <step>]...
//
// With no flag every step runs, in order (CI). The flags choose steps (SSH-194, smoke/steps.mjs):
// a step is named by its number in `--list`, a part of its name or a /regular expression/, and
// a chosen step brings the earlier steps it `needs`, which make the app's state it starts from.
// scripts/full-smoke.ps1 runs it on Windows with testing/docker, and cleans up after itself.
//
// The app is the smoke build (`npm run smoke:build`, `smoke/build.mjs`). It
// runs with a personal folder and a WebView2 profile of its own, so it shares nothing with
// another copy of the app. The home folder stays the person's (WebView2 does not start
// without it), so the user's `~/.ssh/known_hosts` is read as the app reads it: one that
// already holds the server's key makes the test fail where it expects the question. The settings it writes force English (the test reads the interface's texts) and the
// DOM renderer (the test reads the terminal's rows).
//
// Variables (defaults are testing/docker's target, `docker compose up` in testing/docker):
//   SMOKE_APP             the built app (default: target/debug/spelaionssh-desktop[.exe])
//   SMOKE_DRIVER          cdp or webdriver (default: cdp on Windows, webdriver elsewhere)
//   SMOKE_TAURI_DRIVER    tauri-driver (default: tauri-driver, on PATH)
//   SMOKE_NATIVE_DRIVER   WebKitWebDriver, when it is not on PATH
//   SMOKE_WEBDRIVER_PORT  the port tauri-driver listens on (default 4444)
//   SMOKE_CDP_PORT        WebView2's debugging port (default 9555)
//   SMOKE_HOST, SMOKE_PORT the SSH server (default 127.0.0.1, 24222)
//   SMOKE_ALIAS           another name of the same server, for the changed key (default localhost)
//   SMOKE_USER, SMOKE_PASSWORD  (default spelaion, spelaion-test)
//   SMOKE_KEYS            testing/docker's generated keys: the defaults of the two below, and the
//                         keys of the hybrid server, dockerhost and kubehost steps (default
//                         testing/docker/keys; an environment of scripts/testenv.ps1 has its own)
//   SMOKE_KEY             a private key with a passphrase (default SMOKE_KEYS/id_ed25519_pass)
//   SMOKE_FOLLOW_USER, SMOKE_FOLLOW_KEY  a login of the server whose `~/.profile` the SSH-279 step
//                         writes (removed before and after), and its key without a passphrase
//                         (default spelaion-follow, SMOKE_KEYS/id_ed25519)
//   SMOKE_PASSPHRASE      its passphrase (default spelaion-test)
//   SMOKE_COMMAND, SMOKE_EXPECT  a command whose output holds what its line does not
//                         (default `echo smoke-$((40 + 2))`, smoke-42)
//   SMOKE_SHELL           the server's shell, sh or cmd (default: cmd when SMOKE_COMMAND is
//                         written for it, with `^`; else sh)
//   SMOKE_HYBRID          testing/docker's hybrid server, whose post-quantum host key the
//                         first-use question and the padlock name (default 127.0.0.1:24270;
//                         skipped where none answers)
//   SMOKE_HYBRID_BOTH     the same server's listener with its classical key too, whose session
//                         offers the post-quantum one (default the port after SMOKE_HYBRID's)
//   SMOKE_LOCAL_CONTAINER this machine's container whose shell opens from the side panel
//                         (default: testing/docker's target, of compose project
//                         SMOKE_COMPOSE_PROJECT, spelaionssh-testing by default, when it runs)
//   SMOKE_KUBE            a host with kubectl whose workload trio's three pods open in panes
//                         (testing/docker's kubehost, 127.0.0.1:24261 by default, with
//                         `--profile kube`; where none answers, that step says it was skipped)
//   SMOKE_KUBECTL         the kubectl the settings name for the person's own clusters (default
//                         empty: kubectl on the PATH; where there is none, that step says so)
//   SMOKE_K3S             the cluster the person's kubeconfig, written by the smoke, reaches
//                         (testing/docker's k3s, 127.0.0.1:24260 by default, with
//                         `--profile kube`; where none answers, that step says it was skipped)
//   SMOKE_ARTIFACTS       where screenshots and the log go (default smoke/out)
//   SMOKE_SHOW_WINDOW     1 opens the app's windows on the screen, to watch a run. By default they
//                         never show there nor take the focus (smoke/offscreen.mjs, SSH-326)
import { execFile, execFileSync } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { chmodSync, closeSync, constants, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { connect, createServer } from "node:net";
import { dirname, join, resolve } from "node:path";
import { agentsWorkSeen, proposeAsAnAgent, startAgent } from "./agent.mjs";
import { cdp, webdriver } from "./drivers.mjs";
import { removeFolder } from "./folders.mjs";
import { appEnv, refusal } from "./offscreen.mjs";
import { Page } from "./page.mjs";
import { StepError, listText, numberSteps, parseStepArguments, planText, selectSteps, usage } from "./steps.mjs";

const here = import.meta.dirname;
const root = resolve(here, "../../..");
const windows = process.platform === "win32";
// The steps to run (SSH-194), read before anything starts: `--list` and a wrong step name change
// nothing.
const plan = choose(process.argv.slice(2));
// testing/docker's generated keys: its own folder, or an environment's (scripts/testenv.ps1).
const keys = resolve(process.env.SMOKE_KEYS ?? join(root, "testing", "docker", "keys"));

const config = {
  app: process.env.SMOKE_APP ?? join(root, "target", "debug", windows ? "spelaionssh-desktop.exe" : "spelaionssh-desktop"),
  // The command line, whose `spelaionssh mcp` proposes connections as an agent (SSH-276).
  cli: process.env.SMOKE_CLI ?? join(root, "target", "debug", windows ? "spelaionssh.exe" : "spelaionssh"),
  driver: process.env.SMOKE_DRIVER ?? (windows ? "cdp" : "webdriver"),
  tauriDriver: process.env.SMOKE_TAURI_DRIVER ?? "tauri-driver",
  nativeDriver: process.env.SMOKE_NATIVE_DRIVER,
  webdriverPort: Number(process.env.SMOKE_WEBDRIVER_PORT ?? 4444),
  cdpPort: Number(process.env.SMOKE_CDP_PORT ?? 9555),
  host: process.env.SMOKE_HOST ?? "127.0.0.1",
  port: Number(process.env.SMOKE_PORT ?? 24222),
  alias: process.env.SMOKE_ALIAS ?? "localhost",
  user: process.env.SMOKE_USER ?? "spelaion",
  password: process.env.SMOKE_PASSWORD ?? "spelaion-test",
  key: process.env.SMOKE_KEY ?? join(keys, "id_ed25519_pass"),
  passphrase: process.env.SMOKE_PASSPHRASE ?? "spelaion-test",
  followUser: process.env.SMOKE_FOLLOW_USER ?? "spelaion-follow",
  followKey: process.env.SMOKE_FOLLOW_KEY ?? join(keys, "id_ed25519"),
  command: process.env.SMOKE_COMMAND ?? "echo smoke-$((40 + 2))",
  expect: process.env.SMOKE_EXPECT ?? "smoke-42",
  shell: process.env.SMOKE_SHELL ?? (process.env.SMOKE_COMMAND?.includes("^") ? "cmd" : "sh"),
  artifacts: resolve(process.env.SMOKE_ARTIFACTS ?? join(here, "out")),
};

mkdirSync(config.artifacts, { recursive: true });

/** What the moving windows' step types in the server's shell (SSH-41): a mark kept in a
 *  variable of the shell, read back later (the same mark means the same shell, so nothing
 *  reconnected: a reconnect starts another), and a program that keeps printing until it is
 *  stopped. The lines typed never hold what their output does. */
/** The file the transfers step downloads, made on the server and removed after. */
const BIG_FILE = "spelaion-smoke-big.bin";
const SHELLS = {
  sh: {
    // ADR-041: what its server's status line says once the figures are on, and when pointed at.
    // `testing/docker`'s target is Linux and has them.
    figures: { what: "the server's three figures", text: /CPU \d+\s%.*Memory [\d.]+ of [\d.]+\sGB.*Disk \d+\s%/, title: "as the server reports them" },
    setMark: "SMOKE_MARK=mark-$((40 + 1))",
    bar: "echo bar-$((40 + 2))",
    // Typed as the pane beside closes (SSH-290); it prints ready-<n>-42.
    ready: (n) => `echo ready-${n}-$((40 + 2))`,
    // A snippet's `$$` is the shell's `$`: the line sent is `echo snip-$((40 + 3))`.
    snip: "echo snip-$$((40 + 3))",
    snipSent: "echo snip-$((40 + 3))",
    // ADR-031: a team folder's snippet's line, as its file writes it and as a session on
    // config.host gets it; it prints `team-snip-<host>-47`.
    teamSnip: "echo team-snip-${server.host}-$$((40 + 7))",
    teamSnipSent: (host) => `echo team-snip-${host}-$((40 + 7))`,
    echoMark: "echo $SMOKE_MARK",
    program: "top -d 1",
    // procps' top, or busybox's.
    running: String.raw`/^(top -|Load average)/`,
    stop: "q",
    // SSH-43: typed once in an input group, answered by every member.
    groupLine: "echo group-$((40 + 3))",
    // SSH-217: an agent's commands, approved and refused in the app; each prints its name-42.
    approved: "echo approved-$((40 + 2))",
    refused: "echo refused-$((40 + 2))",
    // A sparse file of 1 GiB in the home folder, where the explorer opens (the shell may be
    // elsewhere): made at once, and long enough to download that it is paused before it ends.
    bigFile: `dd if=/dev/zero of="$HOME/${BIG_FILE}" bs=1 count=0 seek=1073741824 2>/dev/null; echo big-made-$((6*7))`,
    bigGone: `rm -f "$HOME/${BIG_FILE}"; echo big-gone-$((6*7))`,
  },
  cmd: {
    // Windows' own OpenSSH server has SFTP and no /proc.
    figures: { what: "that the server has no figures", text: /^No CPU, memory or disk data$/, title: "(/proc)" },
    setMark: "set SMOKE_MARK=mark-4^1",
    bar: "echo bar^-42",
    ready: (n) => `echo ready-${n}^-42`,
    snip: "echo snip^-43",
    snipSent: "echo snip^-43",
    teamSnip: "echo team-snip-${server.host}^-47",
    teamSnipSent: (host) => `echo team-snip-${host}^-47`,
    echoMark: "echo %SMOKE_MARK%",
    program: "ping -t 127.0.0.1",
    running: String.raw`/^Reply from/`,
    stop: "\u0003",
    groupLine: "echo group-4^3",
    approved: "echo approved-4^2",
    refused: "echo refused-4^2",
    bigFile: `fsutil file createnew ${BIG_FILE} 1073741824 >nul && echo big-made-4^2`,
    bigGone: `del ${BIG_FILE} && echo big-gone-4^2`,
  },
};
const SHELL = SHELLS[config.shell];
/** How many lines `closedAndTyped` has typed: its `n`. Up here, since the steps run before the
 *  functions' part of the file is reached. */
let readyProbes = 0;
if (!SHELL) throw new Error(`SMOKE_SHELL is sh or cmd, not ${config.shell}`);
const logLines = [];
function log(line) {
  const text = `[${new Date().toISOString()}] ${String(line).trimEnd()}`;
  logLines.push(text);
  console.log(text);
}

/** A `known_hosts` key that belongs to no server: what the changed key is checked against. */
function strangerKey() {
  const { publicKey } = generateKeyPairSync("ed25519");
  const raw = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url");
  const type = Buffer.from("ssh-ed25519");
  const blob = Buffer.concat([u32(type.length), type, u32(raw.length), raw]);
  return `ssh-ed25519 ${blob.toString("base64")}`;
}

function u32(n) {
  const b = Buffer.alloc(4);
  b.writeUInt32BE(n);
  return b;
}

/** `known_hosts`' name for a host and port. */
function hostName(host, port) {
  return port === 22 ? host : `[${host}]:${port}`;
}

/** The activity bar's MCP agents, which opens the MCP agents page. */
const MCP_BUTTON = `document.querySelector('.activity-button[aria-controls="agents-panel"]')`;

/** The team folder's server, before a pull changes its host. */
const TEAM_HOST_BEFORE = "smoke-before.invalid";

/** The team folder's cluster entry (SSH-199): the smoke kubeconfig's context, at `namespace`. */
function teamCluster(namespace) {
  return `schema_version = 1
name = "Panes"
context = "admin"
namespace = "${namespace}"
`;
}

function teamServer(host, legacy = false) {
  const switched = legacy ? "legacy_algorithms = true\n" : "";
  return `schema_version = 1\nname = "Team web"\nhost = "${host}"\nport = ${config.port}\nuser = "${config.user}"\nauth = ["password"]\n${switched}`;
}

/** A team server that names a user variable and a named secret. */
function namedServer(name) {
  return `schema_version = 1\nname = "${name}"\nhost = "${config.host}"\nport = ${config.port}\nuser = "\${user.smoke_user}"\nauth = ["password"]\npassword = { secret = "keychain:smoke" }\n`;
}

/** The folders the app runs with: its personal folder and WebView2's profile, empty but
 *  for the settings, two servers written as files, and a `known_hosts` that holds a stranger's
 *  key for the alias; and a team folder, not open yet, with one server. */
function folders() {
  const top = mkdtempSync(join(tmpdir(), "spelaion-smoke-"));
  const personal = join(top, "personal");
  const data = join(top, "data");
  for (const dir of [join(personal, "ssh"), join(personal, "servers"), data]) mkdirSync(dir, { recursive: true });
  const quote = (path) => `'${path}'`;
  // The person's own clusters (SSH-101): a kubeconfig of the smoke's, never the person's.
  const kubeconfig = join(top, "kubeconfig.yaml");
  writeFileSync(
    kubeconfig,
    `apiVersion: v1\nkind: Config\nclusters:\n- name: k3s\n  cluster:\n    server: https://${process.env.SMOKE_K3S ?? "127.0.0.1:24260"}\n` +
      `    insecure-skip-tls-verify: true\nusers:\n- name: admin\n  user:\n    token: spelaion-admin-token\n` +
      `contexts:\n- name: admin\n  context:\n    cluster: k3s\n    user: admin\ncurrent-context: admin\n`,
  );
  writeFileSync(
    join(personal, "ssh", "settings.toml"),
    'schema_version = 1\n\n[appearance]\nlanguage = "en"\n\n[terminal]\nrenderer = "dom"\n\n' +
      `[kubernetes]\nkubectl = ${quote(process.env.SMOKE_KUBECTL ?? "")}\nkubeconfig = ${quote(kubeconfig)}\n`,
  );
  writeFileSync(
    join(personal, "servers", "keyed.toml"),
    `schema_version = 1\nname = "Smoke key"\nhost = "${config.host}"\nport = ${config.port}\nuser = "${config.user}"\n` +
      `auth = ["key", "password"]\nidentity_file = ${quote(config.key)}\nenv = "prod"\n` +
      // SSH-174: a forward that starts with the server's sessions and stops with the last.
      `\n[[forwards]]\ntype = "dynamic"\nport = 0\nwith_session = true\n`,
  );
  writeFileSync(
    join(personal, "servers", "changed.toml"),
    `schema_version = 1\nname = "Smoke changed"\nhost = "${config.alias}"\nport = ${config.port}\nuser = "${config.user}"\nauth = ["password"]\nenv = "test"\n`,
  );
  writeFileSync(join(personal, "known_hosts"), `${hostName(config.alias, config.port)} ${strangerKey()}\n`);
  // SSH-428: the mark that an update's installer leaves, for the app to take away as it starts.
  if (windows) writeFileSync(join(personal, "ssh", "agents-installer"), String(Math.floor(Date.now() / 1000)));
  // SSH-232: a cluster entry, whose pods the agents page turns on apart from any server.
  mkdirSync(join(personal, "clusters"), { recursive: true });
  writeFileSync(join(personal, "clusters", "shop.toml"), 'schema_version = 1\ncontext = "smoke"\nnamespace = "shop"\nenv = "test"\n');
  const team = join(top, "smoke-team");
  mkdirSync(join(team, ".spelaion", "servers"), { recursive: true });
  const teamFile = join(team, ".spelaion", "servers", "web.toml");
  writeFileSync(teamFile, teamServer(TEAM_HOST_BEFORE));
  writeFileSync(join(team, ".spelaion", "servers", "named.toml"), namedServer("Team named"));
  writeFileSync(join(team, ".spelaion", "servers", "named2.toml"), namedServer("Team second"));
  // SSH-199: a team folder's cluster entry, at the namespace of testing/docker's trio.
  mkdirSync(join(team, ".spelaion", "clusters"), { recursive: true });
  writeFileSync(join(team, ".spelaion", "clusters", "panes.toml"), teamCluster("spelaion-panes"));
  // Linux's Downloads folder, for the app's `user-dirs.dirs` (`env` below).
  const configHome = join(top, "config");
  mkdirSync(join(top, "downloads"), { recursive: true });
  mkdirSync(configHome, { recursive: true });
  writeFileSync(join(configHome, "user-dirs.dirs"), `XDG_DOWNLOAD_DIR="${join(top, "downloads")}"\n`);
  // The root as the app names it: its canonical path.
  return {
    top,
    personal,
    data,
    configHome,
    aiClients: join(top, "ai-clients"),
    team,
    teamFile,
    teamCluster: join(team, ".spelaion", "clusters", "panes.toml"),
    teamRoot: realpathSync.native(team),
  };
}

const refused = refusal();
if (refused) {
  console.error(refused);
  process.exit(2);
}
const dirs = folders();
const env = {
  ...appEnv(process.env),
  SPELAION_USER_DIR: dirs.personal,
  // The AI clients' files the MCP agents page reads and writes (SSH-300): the test's own, never
  // those of whoever runs it.
  SPELAION_MCP_CLIENTS_HOME: dirs.aiClients,
  SMOKE_SCREEN_FILE: join(config.artifacts, "screen-when-unreachable.png"),
  // A WebView2 profile of its own: one in use by another copy of the app with other
  // switches refuses to start ("the resource is in use").
  WEBVIEW2_USER_DATA_FOLDER: dirs.data,
  XDG_DATA_HOME: dirs.data,
  // On Linux the Downloads folder is the one `user-dirs.dirs` names, and a runner has none: the
  // app gets a configuration folder of its own whose Downloads folder is in the test's folder.
  ...(process.platform === "linux" ? { XDG_CONFIG_HOME: dirs.configHome } : {}),
};
log(`app ${config.app}, driver ${config.driver}, server ${config.user}@${config.host}:${config.port}`);

let driver;
let page;
let step = "start";
let failed = false;
/** What the newcomer's step found, which the steps that need it read: whether this system has a
 *  keychain the named secret was saved in. */
const newcomer = { keychain: false };

/** Starts the app with the smoke test's folders, and a driver for it. */
function launch() {
  return config.driver === "cdp"
    ? cdp({ app: config.app, env, port: config.cdpPort, log })
    : webdriver({
        app: config.app,
        env,
        port: config.webdriverPort,
        tauriDriver: config.tauriDriver,
        nativeDriver: config.nativeDriver,
        log,
      });
}

try {
  driver = await launch();
  page = new Page(driver, log, config.artifacts);
  log(`driving the app with ${driver.name}`);
  step = "start";
  await start(page);
  for (const [i, chosen] of plan.run.entries()) {
    step = chosen.name;
    const why = plan.reasons.get(chosen);
    log(`STEP ${i + 1}/${plan.run.length} #${chosen.index} ${chosen.name}${why ? ` (${why})` : ""}`);
    await chosen.run(page);
  }
  log("SMOKE TEST PASSED");
} catch (error) {
  failed = true;
  log(`SMOKE TEST FAILED at "${step}": ${error.stack ?? error}`);
  if (page) await page.shot(`failed-${step.replace(/\W+/g, "-")}`).catch(() => {});
  if (page) log(`page text: ${await page.text().catch(() => "(unreadable)")}`);
} finally {
  if (driver) await driver.quit().catch(() => {});
  await removeFolder(dirs.top, log);
  writeFileSync(join(config.artifacts, "smoke.log"), `${logLines.join("\n")}\n`);
}
process.exit(failed ? 1 : 0);

/** The steps this run takes, from its command line; prints and exits for `--list`, `--help` and
 *  a selection error. */
function choose(args) {
  let all;
  let selection;
  let chosen;
  try {
    selection = parseStepArguments(args);
    if (selection.help) {
      console.log(usage());
      process.exit(0);
    }
    all = numberSteps(steps());
    chosen = selectSteps(all, selection);
  } catch (error) {
    if (!(error instanceof StepError)) throw error;
    console.error(`smoke/run.mjs: ${error.message}`);
    process.exit(2);
  }
  if (selection.list && !selection.active) {
    console.log(listText(all));
    process.exit(0);
  }
  if (selection.active) console.log(planText(all, chosen, "Step selection"));
  if (selection.list) process.exit(0);
  return chosen;
}

/** Saves the settings with `changes`, as the settings page does. */
function saveSettings(changes) {
  return driver.evaluate(`window.__TAURI_INTERNALS__.invoke('get_settings').then((s) =>
    window.__TAURI_INTERNALS__.invoke('save_settings', { settings: { ...s.settings, ...${JSON.stringify(changes)} } }))`);
}

/** SSH-371: every tab shows its name, cut only past its own limit, and nothing of its label lies
 *  under its close button, whatever badges and state it has. */
async function tabNamesInSight() {
  const wrong = await driver.evaluate(`[...document.querySelectorAll('.tab')].map((tab) => {
    const name = tab.querySelector('.tab-name');
    const last = tab.querySelector('.tab-label').lastElementChild.getBoundingClientRect().right;
    return { says: tab.querySelector('.tab-label').textContent, name: name.clientWidth,
      whole: name.scrollWidth, max: parseFloat(getComputedStyle(name).maxWidth),
      under: last - tab.querySelector('.tab-close').getBoundingClientRect().left };
  }).filter((tab) => tab.name < Math.min(tab.whole, tab.max || Infinity) - 1 || tab.under > 0)`);
  if (wrong.length > 0) throw new Error(`a tab does not show its name, or something lies under its close button: ${JSON.stringify(wrong)}`);
}

/** SSH-131 (CONN-3): two sessions of different environment types are told apart by their text,
 *  never by color alone; the border is on by default, and each setting changes the open ones. */
async function environments(page) {
  // "Smoke changed" is a Test server whose key changed: refused, its tab stays.
  await page.open("Smoke changed");
  await page.waitFor("the refused key", `!!document.querySelector('.tab-panel:not([hidden]) .key-refused')`);
  // "Smoke key" is a Production server; its passphrase is cancelled, so nothing is unlocked.
  await page.open("Smoke key");
  await page.waitForDialog("Unlock private key");
  await page.clickButton("Cancel");
  await page.waitForStatus("Not connected: a question was cancelled.");
  const tabs = await driver.evaluate(`[...document.querySelectorAll('[role=tab]')].map((t) => t.textContent)`);
  if (!tabs.some((t) => t.includes("Smoke changed") && t.includes("Test"))) throw new Error(`no "Test" in its tab: ${tabs}`);
  if (!tabs.some((t) => t.includes("Smoke key") && t.includes("Production"))) throw new Error(`no "Production" in its tab: ${tabs}`);
  await tabNamesInSight();
  // SSH-268: the type is the status line's badge, before the name; no header above the terminal.
  const line = await driver.evaluate(`(() => {
    const line = document.querySelector('.tab-panel:not([hidden]) .session-status');
    const who = line?.querySelector('.session-who');
    const body = document.querySelector('.tab-panel:not([hidden]) .pane-body');
    const terminal = document.querySelector('.tab-panel:not([hidden]) .terminal-host');
    return {
      first: who?.firstElementChild?.className ?? '',
      badge: who?.querySelector('.session-badge')?.textContent ?? '',
      title: who?.querySelector('.session-badge')?.title ?? '',
      name: who?.querySelector('.session-name')?.textContent ?? '',
      header: !!document.querySelector('.tab-panel:not([hidden]) .pane-header'),
      gap: terminal && body ? terminal.getBoundingClientRect().top - (body.getBoundingClientRect().top + body.clientTop) : null,
    };
  })()`);
  if (!(line.badge === "Production" && line.title === "Production" && line.first.includes("session-badge") && line.first.includes("badge-solid") && line.name === "Smoke key")) {
    throw new Error(`the status line does not name its type before its name: ${JSON.stringify(line)}`);
  }
  // No group, no header: the terminal starts at the pane's top.
  if (line.header || line.gap === null || Math.abs(line.gap) > 2) throw new Error(`a header still stands above the terminal: ${JSON.stringify(line)}`);
  log(`the pane's type is in its status line ("${line.badge}" before "${line.name}"), and the terminal starts ${line.gap} px under the pane's top`);
  // Made short, the name goes first, then the badge down to its first letters; the state stays whole.
  const short = await driver.evaluate(`(() => {
    const line = document.querySelector('.tab-panel:not([hidden]) .session-status');
    const who = line.querySelector('.session-who');
    const badge = who.querySelector('.session-badge');
    const name = who.querySelector('.session-name');
    const state = line.querySelector('.session-state');
    const room = state.getBoundingClientRect().width;
    const style = getComputedStyle(line);
    const around = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + parseFloat(style.columnGap || '0');
    const least = parseFloat(getComputedStyle(who).minWidth);
    line.style.boxSizing = 'border-box';
    line.style.width = (around + room + least) + 'px';
    const result = {
      // The badge keeps what the least leaves after the gap before the (empty) name.
      least: least - parseFloat(getComputedStyle(who).columnGap || '0'),
      name: name.clientWidth,
      badge: badge.clientWidth,
      badgeCut: badge.scrollWidth > badge.clientWidth,
      stateWhole: Math.abs(state.getBoundingClientRect().width - room) < 1,
    };
    line.style.width = '';
    line.style.boxSizing = '';
    return result;
  })()`);
  if (!(short.name === 0 && short.badgeCut && short.badge > 0 && short.badge >= short.least - 1 && short.stateWhole)) {
    throw new Error(`made short, the line did not cut the name, then the badge to its first letters: ${JSON.stringify(short)}`);
  }

  // ADR-027: in Spanish a built-in type is worded in Spanish, in the tree, the tab and the status line.
  const TABS = `[...document.querySelectorAll('[role=tab]')].map((t) => t.textContent)`;
  const HEADER = `(document.querySelector('.tab-panel:not([hidden]) .session-status .session-badge')?.textContent ?? '')`;
  const TREE_BADGE = `[...document.querySelectorAll('[role=tree] .connection-text')]
    .find((row) => row.querySelector('.connection-name')?.textContent === 'Smoke key')?.querySelector('.badge')?.textContent`;
  await saveSettings({ language: "es" });
  await page.waitFor("the tree's badge in Spanish", `${TREE_BADGE} === 'Producción'`);
  await page.waitFor(
    "the tabs in Spanish",
    `${TABS}.some((t) => t.includes('Smoke key') && t.includes('Producción')) && ${TABS}.some((t) => t.includes('Smoke changed') && t.includes('Pruebas'))`,
  );
  await page.waitFor("the status line's badge in Spanish", `${HEADER}.includes('Producción')`);
  await tabNamesInSight();
  await page.shot("05e-environments-es");
  await saveSettings({ language: "en" });
  await page.waitFor("the tree's badge in English again", `${TREE_BADGE} === 'Production' && ${HEADER}.includes('Production')`);
  const PANE = `document.querySelector('.tab-panel:not([hidden]) .pane-body')`;
  await page.waitFor("the border, on by default", `${PANE}?.hasAttribute('data-environment-border') && ${PANE}.dataset.environment === 'red'`);
  await page.shot("05e-environments");

  // The terminal's background, whichever of its layers draws it.
  const BACKGROUND = `['.xterm', '.xterm-viewport', '.xterm-screen', '.xterm-rows', '.xterm-scrollable-element']
    .map((part) => document.querySelector('.tab-panel:not([hidden]) ' + part))
    .filter((e) => e).map((e) => getComputedStyle(e).backgroundColor).join(' ')`;
  await page.waitFor("the open terminal", terminalsThere(1));
  const plain = await driver.evaluate(BACKGROUND);
  await saveSettings({ environmentBorder: false, environmentTint: true });
  await page.waitFor("no border on the open session", `!${PANE}.hasAttribute('data-environment-border')`);
  const tint = await page.waitFor("the open terminal tinted", `(${BACKGROUND}) !== ${JSON.stringify(plain)} && (${BACKGROUND})`);
  log(`the terminal's background: ${plain}, tinted ${tint}`);
  await page.shot("05f-environment-tint");
  await saveSettings({ environmentBorder: true, environmentTint: false });
  await page.waitFor("the border back, and the tint gone", `${PANE}.hasAttribute('data-environment-border') && (${BACKGROUND}) === ${JSON.stringify(plain)}`);
  await page.closeTab("Smoke key");
  await page.closeTab("Smoke changed");
}

/** An expression for the rows of the terminal of the tab in front, as text. */
function rows() {
  return `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].map((r) => r.textContent)`;
}


/** Presses Ctrl+Shift+`key` in the page, as the app's keys hear it. */
function pressCtrlShift(key) {
  return driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, ctrlKey: true, shiftKey: true, bubbles: true }))`,
  );
}

/** Watches, in the window `label`, the view its next terminal attaches as, from the page's own calls
 *  to the core (Tauri sends each with `fetch`, its command the last part of the address). With
 *  `hold`, the page gets the core's answer to `attach_view` only once `released` is set, however
 *  soon the core gave it. Called before the tab goes there: a page tells nobody what it called
 *  before. */
async function watchViews(label, { hold = false } = {}) {
  await driver.evaluateIn(label, `(() => {
    const watched = window.smokeViews !== undefined;
    window.smokeViews = { released: ${!hold}, attached: false, acknowledged: false };
    if (watched) return true;
    const real = window.fetch;
    window.fetch = async function (address, ...rest) {
      const command = String(address?.url ?? address).split('/').pop();
      const views = window.smokeViews;
      const response = await real.call(this, address, ...rest);
      if (command === 'acknowledge_view') views.acknowledged = true;
      if (command === 'attach_view') {
        views.attached = true;
        while (!views.released) await new Promise((done) => setTimeout(done, 20));
      }
      return response;
    };
    return true;
  })()`);
}

/** Waits until the core takes what is typed in the terminal that just came to this window, which
 *  `watchViews` watches: until its view has acknowledged its rebuilt screen, what is typed is
 *  dropped (ADR-020). Never by typing until something answers: a line typed again hides one that
 *  was lost (SSH-391). */
function waitUntilHeard(page) {
  return page.waitFor("the moved terminal taking what is typed", "window.smokeViews.acknowledged");
}

/** The tab in front goes to the other open window, by its menu, and that window is driven. */
async function moveToOtherWindow(page, label) {
  await page.openMenu("the tab in front", `document.querySelector('[role=tab][aria-selected=true]')`);
  await page.act("the menu's Move to the other window", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.startsWith('Move to ') && !e.textContent.includes('new window'))`, "(e) => e.click()");
  await driver.switchTo(label);
  await page.waitFor("the moved tab's terminal", `document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host .xterm').length === 1`);
}

/** SSH-391: the core's answer to `attach_view`, with the view's number, can reach the page after
 *  the terminal has drawn its screen: nothing orders them. Here it always does. What is typed
 *  before it is dropped and never sent later (ADR-020); a line typed once after it is answered,
 *  though the shell wrote nothing in between. */
async function movedTabTakesKeys(page) {
  const second = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('open_window', { tabs: [] })`);
  await page.waitFor("a second window", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 1)`);
  await watchViews(second, { hold: true });
  await moveToOtherWindow(page, second);
  await page.waitFor("the core's answer, held back", "window.smokeViews.attached");
  await page.waitFor("the shell's prompt drawn", `/[$#>]$/.test((${rows()}.filter((r) => r.trim() !== '').at(-1) ?? '').trim())`);
  await page.typeInTerminal(SHELL.ready(3911));
  // Long enough for the screen to be drawn whole, which nothing on the page says.
  await new Promise((done) => setTimeout(done, 500));
  if (await driver.evaluate("window.smokeViews.acknowledged")) throw new Error("the page acknowledged a view the core had not named to it");
  await driver.evaluate("(window.smokeViews.released = true)");
  await waitUntilHeard(page);
  await page.typeInTerminal(SHELL.ready(3912));
  await page.waitForTerminal("ready-3912-42");
  if (await driver.evaluate(`${rows()}.some((r) => r.includes('ready-3911'))`)) throw new Error("what was typed before the view was named was sent later");
  log("a line typed once in the moved tab was answered, though the core's answer came after its screen");

  await watchViews("main");
  await moveToOtherWindow(page, "main");
  await driver.evaluateIn(second, `(window.__TAURI_INTERNALS__.invoke('close_window'), true)`);
  await page.waitFor("the second window closed", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 0)`);
  await waitUntilHeard(page);
  await page.typeInTerminal(SHELL.ready(3913));
  await page.waitForTerminal("ready-3913-42");
}

/** SSH-41 (WORK-3, ADR-004): a tab moves to a new window and back with its session, never a
 *  reconnect; its screen is rebuilt there; and a question is asked in the window that asked. */
async function moveTopAndBack(page) {
  await page.typeInTerminal(SHELL.setMark);
  await page.typeInTerminal(SHELL.program);
  await page.waitFor(`"${SHELL.program}" on the screen`, `${rows()}.some((r) => ${SHELL.running}.test(r.trim()))`);
  const session = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.map((x) => x.session))`);
  // Ctrl+Shift+M: the tab in front to a new window.
  await pressCtrlShift("M");
  await page.waitFor("the tab gone from the first window", `document.querySelectorAll('[role=tab]').length === 0`);
  await driver.switchTo("window-1");
  await page.waitFor("the moved tab in the new window", `[...document.querySelectorAll('[role=tab]')].some((t) => t.textContent.includes('Smoke password'))`);
  await page.waitFor(`"${SHELL.program}" rebuilt and running in the new window`, `${rows()}.some((r) => ${SHELL.running}.test(r.trim()))`);
  const moved = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.map((x) => x.session))`);
  if (JSON.stringify(moved) !== JSON.stringify(session)) throw new Error(`the sessions changed: ${session} became ${moved}`);
  await page.shot("05c-moved-to-new-window");

  // A question is asked in the window that asked: this one, never the first. (A second
  // session of "Smoke password" would share its connection and ask nothing, ADR-021.)
  await page.open("Smoke key");
  await page.waitForDialog("Unlock private key");
  const elsewhere = await driver.evaluateIn("main", `document.querySelector('dialog[open]')?.innerText ?? null`);
  if (elsewhere) throw new Error(`the first window shows a question it did not ask: ${elsewhere}`);
  await page.clickButton("Cancel");
  await page.waitForStatus("Not connected: a question was cancelled.");
  await page.closeTab("Smoke key");

  // Back, by the tab's menu: "Move to" the first window, named by its title.
  await watchViews("main");
  const tab = await page.mark("the moved tab", `[...document.querySelectorAll('[role=tab]')].find((t) => t.textContent.includes('Smoke password'))`);
  await driver.evaluate(`(() => { const b = document.querySelector(${JSON.stringify(tab)}).getBoundingClientRect();
    document.querySelector(${JSON.stringify(tab)}).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 5, clientY: b.top + 5 })); })()`);
  const item = await page.mark("the menu's Move to the first window", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.startsWith('Move to SpelaionSSH'))`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).click()`);
  await page.waitFor("no tab left in the new window", `document.querySelectorAll('[role=tab]').length === 0`);
  // An empty window closes at once when asked: not awaited, since the page goes with it.
  await driver.evaluate(`(window.__TAURI_INTERNALS__.invoke('close_window'), true)`);
  await driver.switchTo("main");
  await page.waitFor("the new window closed", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 0)`);
  await page.waitFor("the tab back in the first window", `[...document.querySelectorAll('[role=tab]')].some((t) => t.textContent.includes('Smoke password'))`);
  await page.waitFor(`"${SHELL.program}" rebuilt and running in the first window`, `${rows()}.some((r) => ${SHELL.running}.test(r.trim()))`);
  await page.shot("05d-moved-back");
  // The program stops; the same shell is there, with the mark set before the moves.
  await waitUntilHeard(page);
  const input = await page.mark("the terminal's input", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
  await driver.typeInto(input, SHELL.stop);
  // busybox's top leaves its last screen where it was: the shell's prompt comes after it.
  await page.waitFor("the shell's prompt again", `/[$>]$/.test((${rows()}.filter((r) => r.trim() !== '').at(-1) ?? '').trim())`);
  await page.typeInTerminal(SHELL.echoMark);
  await page.waitFor("the mark set before the moves", `${rows()}.some((r) => r.trim() === 'mark-41')`);
  log("the same shell after both moves: its mark is still set");
}

/** Clicks the item `text` of the tab named `name`'s menu, opened as a right click does. */
async function tabMenu(page, name, text) {
  await page.openMenu(`the tab "${name}"`, `[...document.querySelectorAll('[role=tab]')].find((t) => t.textContent.includes(${JSON.stringify(name)}))`);
  await page.act(`the tab's menu's "${text}"`, `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === ${JSON.stringify(text)})`, `(e) => e.click()`);
}

/** SSH-316: in the profile editor a SOCKS4 proxy asks for its user id and has no password field,
 *  even after a password was typed for SOCKS5; its file is the one SpelaionDB writes, and it opens
 *  again as it was saved. */
async function socks4Profile(page) {
  const labels = `[...document.querySelectorAll('dialog[open] label')].map((l) => l.textContent.trim())`;
  await page.clickButton("Network profiles…", { label: true });
  await page.waitForDialog("A network profile is a route");
  await page.clickButton("New profile…");
  await page.waitForDialog("New network profile");
  await page.fill("Name", "smoke/socks4");
  await page.clickButton("Remove hop 1", { label: true });
  const proxy = await page.mark("the proxy's checkbox", `[...document.querySelectorAll('dialog[open] .check-field')].find((l) => l.textContent.trim() === 'Start the route through a proxy')?.querySelector('input')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(proxy)}).click()`);
  await page.fill("Host", "proxy.example.test");
  await page.fill("Proxy user", "ops");
  await page.fill("Password reference", "keychain");
  await page.select("Type", "socks4");
  await page.waitFor("SOCKS4's fields", `(() => { const l = ${labels}; return l.includes('Proxy user ID') && !l.includes('Password reference'); })()`);
  await page.accessible("the profile editor with a SOCKS4 proxy");
  await page.shot("55-profile-socks4");
  await page.clickButton("Create profile");
  await page.waitForDialog("proxy proxy.example.test:1080");
  const written = readFileSync(join(dirs.personal, "tunnels", "smoke", "socks4.toml"), "utf8");
  const expected = 'schema_version = 1\n\n[proxy]\ntype = "socks4"\nhost = "proxy.example.test"\nport = 1080\nuser = "ops"\n';
  if (written !== expected) throw new Error(`the profile's file is not SpelaionDB's: ${written}`);
  await page.clickButton("Edit smoke/socks4…", { label: true });
  await page.waitFor("the profile opened again as SOCKS4", `(() => { const l = ${labels}; return l.includes('Proxy user ID') && !l.includes('Password reference'); })()`);
  await page.clickButton("Cancel");
  await page.clickButton("Done");
  await page.waitFor("the profiles closed", `!document.querySelector('dialog[open]')`);
}

/** SSH-405: a network profile of only a program that runs before its route, written in the editor.
 *  The stand-in is this Node, running a script that writes down each run and what it was given, and
 *  ends as the step says. The server is a port nothing listens on: ended badly, the program stops
 *  the opening before any connection; ended well, the opening goes on, and fails for the server. */
async function profileProgram(page) {
  const script = join(dirs.top, "before-route.mjs");
  const out = join(dirs.top, "before-route.jsonl");
  const ends = join(dirs.top, "before-route.code");
  const server = join(dirs.personal, "servers", "before-route.toml");
  writeFileSync(
    script,
    'import { appendFileSync, readFileSync } from "node:fs";\nconst [out, ends, ...given] = process.argv.slice(2);\nappendFileSync(out, JSON.stringify(given) + "\\n");\nconsole.log("the stand-in VPN ran");\nprocess.exitCode = Number(readFileSync(ends, "utf8"));\n',
  );
  const runs = () => (existsSync(out) ? readFileSync(out, "utf8").trim().split("\n") : []);
  await page.clickButton("Network profiles…", { label: true });
  await page.waitForDialog("A network profile is a route");
  await page.clickButton("New profile…");
  await page.waitForDialog("New network profile");
  await page.fill("Name", "smoke/vpn");
  await page.clickButton("Remove hop 1", { label: true });
  const first = await page.mark("the program's checkbox", `[...document.querySelectorAll('dialog[open] .check-field')].find((l) => l.textContent.trim() === 'Run a program first')?.querySelector('input')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(first)}).click()`);
  await page.fill("Program", process.execPath);
  await page.fill("Time limit (s)", "20");
  const args = await page.field("Arguments");
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(args)});
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(e, ${JSON.stringify([script, out, ends, "--name=two words", "", "$HOME; exit"].join("\n"))});
    e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await page.accessible("the profile editor with a program that runs first");
  await page.shot("56-profile-before");
  await page.clickButton("Create profile");
  await page.waitForDialog(`runs ${process.execPath}`);
  await page.clickButton("Done");
  await page.waitFor("the profiles closed", `!document.querySelector('dialog[open]')`);

  // A port nothing listens on: opened to be told a free one, then closed.
  const port = await new Promise((done, fail) => {
    const listener = createServer().once("error", fail);
    listener.listen(0, "127.0.0.1", () => {
      const { port } = listener.address();
      listener.close(() => done(port));
    });
  });
  writeFileSync(server, `schema_version = 1\nname = "Smoke before"\nhost = "127.0.0.1"\nport = ${port}\nuser = "ops"\ntunnel = "smoke/vpn"\n`);
  try {
    writeFileSync(ends, "3");
    await page.open("Smoke before");
    await page.waitForStatus("which the network profile smoke/vpn runs before its route opens, ended with exit status 3.");
    await page.waitFor("what the program wrote, in the terminal", `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => r.textContent.trim() === 'the stand-in VPN ran')`);
    await page.shot("56b-profile-before-failed");
    if (runs().length !== 1) throw new Error(`the program ran ${runs().length} times for one opening`);
    const given = JSON.stringify(["--name=two words", "", "$HOME; exit"]);
    if (runs()[0] !== given) throw new Error(`the program was given ${runs()[0]}`);
    await page.closeTab("Smoke before");
    writeFileSync(ends, "0");
    await page.open("Smoke before");
    await page.waitFor(
      "the opening going on to the server, which nothing answers for",
      `(() => { const t = document.querySelector('.tab-panel:not([hidden]) .session-status')?.innerText ?? ''; return t.includes('Could not reach') && t; })()`,
    );
    if (runs().length !== 2) throw new Error(`the program ran ${runs().length} times for two openings`);
    await page.closeTab("Smoke before");
  } finally {
    rmSync(server, { force: true });
  }
  await page.waitFor("the server gone from the tree", `![...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke before'))`);
}

/** SSH-279: on a login whose `~/.profile` has no snippet (the step's own `rm`, typed as the
 *  person would, in a tab closed before the step's own), "Add to my startup file" shows the shell, the file and the exact text, and
 *  Add writes it over the explorer's file channel: nothing is typed into the terminal for it (a
 *  `cat` reading the shell's input meanwhile gets no byte), and the explorer says it was added. A new shell of the login (a second tab) then reports its
 *  directory, and its explorer follows a `cd`. The file is removed at the end. */
async function addToStartupFile(page) {
  const folder = `/tmp/smoke follow ${process.pid}`;
  const before = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true]')?.textContent ?? null`);
  // The login's server, only for this step: other steps count the tree's rows.
  const server = join(dirs.personal, "servers", "follow.toml");
  writeFileSync(
    server,
    `schema_version = 1\nname = "Smoke follow"\nhost = "${config.host}"\nport = ${config.port}\nuser = "${config.followUser}"\n` +
      `auth = ["key"]\nidentity_file = '${config.followKey}'\n`,
  );
  // The tree is where the server is opened from: the side panel is shown if it was hidden.
  const hidden = await driver.evaluate(`!document.querySelector('#connections-panel')`);
  if (hidden) {
    await page.clickButton("Connections", { label: true });
    await page.waitFor("the connections", `!!document.querySelector('#connections-panel')`);
  }
  try {
    await page.waitFor("the follow server in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke follow'))`);
    await followThroughStartupFile(page, folder);
  } finally {
    rmSync(server, { force: true });
  }
  await page.waitFor("the follow server gone from the tree", `![...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke follow'))`);
  if (hidden) {
    await page.clickButton("Connections", { label: true });
    await page.waitFor("the side panel hidden again", `!document.querySelector('#connections-panel')`);
  }
  // The tab in front before, in front again for the steps after.
  if (before !== null) {
    await driver.evaluate(`[...document.querySelectorAll('[role=tab]')].find((t) => t.textContent === ${JSON.stringify(before)})?.click()`);
    await page.waitFor("the tab in front before", `document.querySelector('[role=tab][aria-selected=true]')?.textContent === ${JSON.stringify(before)}`);
  }
}

/** Types `line` in the active tab's terminal once its prompt is there, again every 3 s until
 *  `answer` is a row of its own: a BusyBox shell just started loses what arrives before it reads. */
async function typeUntilAnswered(page, line, answer) {
  await page.waitFor("the shell's prompt", `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => /[#$] *$/.test(r.textContent.trimEnd()))`);
  const answered = `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => r.textContent.trim() === ${JSON.stringify(answer)})`;
  const input = await page.mark("the terminal's input", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
  for (let attempt = 1; ; attempt++) {
    await sendToTerminal(page, input, () => driver.typeInto(input, line));
    await sendToTerminal(page, input, () => driver.pressEnter(input));
    log(`typed "${line}" in the terminal`);
    try {
      await page.waitFor(`"${answer}" in the terminal`, answered, 3_000);
      return;
    } catch (error) {
      if (attempt === 10) throw error;
    }
  }
}

/** Sends keys to a terminal's input, focused first. WebKitGTK refuses keys ("element not
 *  interactable") while a tab just opened from the tree is still settling its focus: the
 *  terminal is focused again and the same keys sent again, so no half-typed line is left. */
async function sendToTerminal(page, input, send) {
  for (let attempt = 1; ; attempt++) {
    await page.waitFor(
      "the terminal focused",
      `(() => { const e = document.querySelector(${JSON.stringify(input)}); e?.focus(); return !!e && document.activeElement === e; })()`,
    );
    try {
      await send();
      return;
    } catch (error) {
      if (attempt === 10 || !/not interactable/.test(String(error))) throw error;
      log(`the terminal refused the keys (${String(error).split("\n")[0].slice(-60)}), sent again`);
      await new Promise((done) => setTimeout(done, 300));
    }
  }
}

/** Waits until `count` tabs are named `name` and the newest of them is in front, its own panel
 *  the one shown: until then "the active tab" is still the one in front before (another
 *  connected session), and keys sent to it go to a terminal being hidden. */
async function waitForNewestTabInFront(page, name, count) {
  await page.waitFor(
    `the newest "${name}" tab in front`,
    `(() => { const tabs = [...document.querySelectorAll('[role=tab]')].filter((t) => t.textContent.includes(${JSON.stringify(name)}));
       const newest = tabs.at(-1); const shown = document.querySelector('.tab-panel:not([hidden])');
       return tabs.length === ${count} && newest?.getAttribute('aria-selected') === 'true' && !!shown && shown.id === newest.getAttribute('aria-controls'); })()`,
  );
}

/** SSH-279's step itself, once the login's server is in the tree. */
async function followThroughStartupFile(page, folder) {
  // No snippet: a run stopped halfway may have left one, which a shell reads as it starts, so
  // it is removed in a tab of its own and the step starts again from a new one.
  await page.open("Smoke follow");
  await waitForNewestTabInFront(page, "Smoke follow", 1);
  await page.waitForStatus("Connected");
  await typeUntilAnswered(page, "rm -f ~/.profile; echo removed-$((40 + 4))", "removed-44");
  await page.closeTab("Smoke follow");
  await page.waitFor("the cleaning tab closed", `![...document.querySelectorAll('[role=tab]')].some((t) => t.textContent.includes('Smoke follow'))`);
  await page.open("Smoke follow");
  await waitForNewestTabInFront(page, "Smoke follow", 1);
  await page.waitForStatus("Connected");
  await tabMenu(page, "Smoke follow", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const follow = await page.mark("Follow the terminal", `${explorer()}?.querySelector('.files-follow input, button.files-follow')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(follow)}).click()`);
  // Its shell reports nothing: the snippet, with the button.
  await page.waitFor("the snippet", `(${explorer()}?.querySelector('.files-snippet-code')?.textContent ?? '').startsWith('__spelaion_cwd')`);
  // What is promised is that nothing reaches the shell's input. The screen is no witness: the
  // login may still be drawing its banner and prompt (SSH-288). A `cat` reads the terminal
  // while the snippet is added, byte by byte (`-icanon`: a line with no Enter counts too), once
  // the new shell answers, since a BusyBox shell just started loses what arrives before it reads.
  const captured = `/tmp/spelaion-follow-input-${process.pid}`;
  await typeUntilAnswered(page, "echo ready-$((40 + 7))", "ready-47");
  const terminal = await page.mark("the terminal's input", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
  const capture =
    `stty -icanon min 1 time 0; echo reading-$((40 + 8)); timeout 10 cat > ${captured}; stty icanon; ` +
    `echo "input-bytes:$(wc -c < ${captured} | tr -d ' ')"; rm -f ${captured}`;
  await sendToTerminal(page, terminal, () => driver.typeInto(terminal, capture));
  await sendToTerminal(page, terminal, () => driver.pressEnter(terminal));
  await page.waitForTerminal("reading-48");
  const inputBytes = `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].map((r) => r.textContent.trim()).find((r) => /^input-bytes:\\d+$/.test(r))`;
  await page.clickButton("Add to my startup file");
  await page.waitForDialog("Add to your startup file?");
  await page.select("Shell", "sh");
  const asked = await page.waitFor(
    "the file and the exact text for sh",
    `(() => { const d = document.querySelector('dialog[open]'); const t = d?.innerText ?? ''; const code = d?.querySelector('.files-snippet-code')?.textContent ?? '';
       return t.includes('~/.profile') && t.includes('next shell') && code.startsWith('# >>> SpelaionSSH') && code.includes('PS1=') && t; })()`,
  );
  log(`the confirmation: ${asked.replace(/\s+/g, " ").slice(0, 160)}…`);
  await page.accessible("the startup file's confirmation");
  await page.shot("05d-add-to-startup-file");
  await page.clickButton("Add");
  await page.waitFor("the explorer saying it was added", `(${explorer()}?.innerText ?? '').includes('Added to ~/.profile. Open a new shell to follow the terminal.')`);
  const early = await driver.evaluate(`${inputBytes} ?? null`);
  if (early !== null) throw new Error(`the cat reading the terminal ended (${early}) before the snippet was added: it saw only part of it`);
  const got = await page.waitFor("what reached the shell's input while the snippet was added", inputBytes);
  if (got !== "input-bytes:0") throw new Error(`something was typed into the terminal while the snippet was added: its shell's input got ${got.slice("input-bytes:".length)} bytes`);
  await page.shot("05e-added-to-startup-file");
  log("Add to my startup file wrote ~/.profile, nothing typed into the terminal");

  // A new shell of the login reads it, and says where it is: its explorer follows a cd.
  await tabMenu(page, "Smoke follow", "Duplicate");
  await waitForNewestTabInFront(page, "Smoke follow", 2);
  await page.waitForStatus("Connected");
  // A duplicated tab keeps its files panel, not following yet.
  await page.waitFor("the new tab's explorer", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const followed = await page.mark("Follow the terminal in the new tab", `${explorer()}?.querySelector('.files-follow input, button.files-follow')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(followed)}).click()`);
  await typeUntilAnswered(page, `mkdir -p "${folder}" && cd "${folder}" && echo moved-$((40 + 6))`, "moved-46");
  await page.waitFor("the explorer following the new shell's cd", `${explorer()}?.querySelector('.files-path')?.value === ${JSON.stringify(folder)}`);
  if (await driver.evaluate(`!!${explorer()}.querySelector('.files-snippet')`)) throw new Error("the new shell did not report its directory");
  await page.shot("05f-new-shell-followed");
  log(`a new shell read ~/.profile and the explorer followed its cd to ${folder}`);
  await typeUntilAnswered(page, `cd / && rm -rf "${folder}" ~/.profile; echo cleaned-$((40 + 5))`, "cleaned-45");
  // The new shell's clean exit closes its tab (SSH-263); then the first tab is closed.
  const input = await page.mark("the new shell's input", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
  await sendToTerminal(page, input, () => driver.typeInto(input, "exit"));
  await sendToTerminal(page, input, () => driver.pressEnter(input));
  await page.waitFor("the new shell's tab closed", `[...document.querySelectorAll('[role=tab]')].filter((t) => t.textContent.includes('Smoke follow')).length === 1`);
  await page.closeTab("Smoke follow");
}

/** The active tab's explorer, as an expression. */
function explorer() {
  return `document.querySelector('.tab-panel:not([hidden]) .files')`;
}

/** What finds the row of `name` in the server's files beside the terminal, in view. The list draws
 *  only the rows near its view (`rowWindow`), so in a folder that holds more, one further down is
 *  not in the page: each look that does not find it scrolls the list a view on, and from its end
 *  back to its start. For `Page.act` and `Page.openMenu`, which look until it is there. */
function serverFileRow(name) {
  return `(() => {
    const list = ${explorer()}?.querySelector('.files-remote .files-list');
    if (!list) return null;
    const row = [...list.querySelectorAll('.files-row')].find((r) => r.querySelector('.files-name')?.textContent === ${JSON.stringify(name)});
    if (row) row.scrollIntoView({ block: 'nearest' });
    else list.scrollTop = list.scrollTop + list.clientHeight < list.scrollHeight - 1 ? list.scrollTop + list.clientHeight : 0;
    return row;
  })()`;
}

/** SSH-58 (FILE-7): beside a terminal, the explorer follows the directory its shell reports
 *  once the shell has the snippet the explorer shows; a name the shell printed, selected (a
 *  double click) and opened from the terminal's menu, opens in the explorer, taken from that
 *  directory, its file selected; and "Download" queues it to the Downloads folder, where it
 *  arrives. Only where the server's shell is sh: cmd has no snippet. */
async function terminalPaths(page) {
  const folder = `/tmp/smoke paths ${process.pid}`;
  const file = `spelaion-smoke-${process.pid}.log`;
  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const follow = await page.mark("Follow the terminal", `${explorer()}?.querySelector('.files-follow input, button.files-follow')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(follow)}).click()`);
  // The shell has said nothing yet: the explorer shows what to add to it, for the shell chosen.
  const shell = await page.mark("the snippet's shell", `${explorer()}?.querySelector('.files-snippet select')`);
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(shell)});
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, 'sh');
    e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  const snippet = await page.waitFor("the sh snippet", `(() => { const t = ${explorer()}?.querySelector('.files-snippet-code')?.textContent ?? ''; return t.startsWith('__spelaion_cwd') && t.includes('PS1=') && t; })()`);
  await page.shot("05b-follow-snippet");
  for (const line of snippet.split("\n")) await page.typeInTerminal(line);
  // The person's own cd, into a folder with a space in its name.
  await page.typeInTerminal(`mkdir -p "${folder}" && echo smoke-log > "${folder}/${file}" && cd "${folder}"`);
  await page.waitFor("the explorer following the cd", `${explorer()}?.querySelector('.files-path')?.value === ${JSON.stringify(folder)}`);
  await page.waitFor("the file in the folder followed", `[...${explorer()}.querySelectorAll('.files-row')].some((r) => r.textContent.includes(${JSON.stringify(file)}))`);
  if (await driver.evaluate(`!!${explorer()}.querySelector('.files-snippet')`)) throw new Error("the snippet stayed once the shell reported its directory");
  log(`the explorer followed the shell's cd to ${folder}`);
  await page.shot("05c-followed");

  // Not following any more, the explorer elsewhere: the path bar takes "/".
  await driver.evaluate(`document.querySelector(${JSON.stringify(follow)}).click()`);
  const bar = await page.mark("the path bar", `${explorer()}.querySelector('.files-path')`);
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(bar)});
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, '/');
    e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await driver.pressEnter(bar);
  await page.waitFor("the root in the explorer", `${explorer()}.querySelector('.files-path').value === '/' && [...${explorer()}.querySelectorAll('.files-row')].some((r) => r.textContent.trim().startsWith('tmp'))`);

  // The file's name as the shell prints it, selected with a double click, from the menu.
  await page.typeInTerminal(`echo ${file}`);
  await page.waitForTerminal(file);
  const chooseFromTerminal = async (text) => {
    await driver.evaluate(`(() => {
      const row = [...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].filter((r) => r.textContent.trim() === ${JSON.stringify(file)}).at(-1);
      const b = row.getBoundingClientRect();
      const at = { bubbles: true, cancelable: true, button: 0, clientX: b.left + 4, clientY: b.top + b.height / 2 };
      row.dispatchEvent(new MouseEvent('mousedown', { ...at, detail: 1 }));
      row.dispatchEvent(new MouseEvent('mouseup', { ...at, detail: 1 }));
      row.dispatchEvent(new MouseEvent('mousedown', { ...at, detail: 2 }));
      row.dispatchEvent(new MouseEvent('mouseup', { ...at, detail: 2 }));
      row.dispatchEvent(new MouseEvent('contextmenu', { ...at, button: 2 }));
    })()`);
    const item = await page.mark(`the terminal's menu's "${text}"`, `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === ${JSON.stringify(text)} && e.getAttribute('aria-disabled') !== 'true' && !e.disabled)`);
    await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).click()`);
  };
  await chooseFromTerminal("Open in files");
  await page.waitFor("the shell's folder opened from the terminal", `${explorer()}.querySelector('.files-path').value === ${JSON.stringify(folder)}`);
  await page.waitFor("the file selected in it", `[...${explorer()}.querySelectorAll('.files-row[aria-selected=true]')].some((r) => r.textContent.includes(${JSON.stringify(file)}))`);
  log(`"${file}" selected in the terminal opened in the explorer, taken from the shell's directory`);
  await page.shot("05d-opened-from-terminal");

  await chooseFromTerminal("Download");
  const queued = await page.waitFor("the download queued", `(() => { const t = ${explorer()}.querySelector('.files-status')?.textContent ?? ''; return t.startsWith(${JSON.stringify(`${file} is queued to `)}) && t; })()`);
  const local = queued.slice(`${file} is queued to `.length, queued.lastIndexOf(": Transfers shows it."));
  const deadline = Date.now() + 30_000;
  while (!(existsSync(local) && readFileSync(local, "utf8") === "smoke-log\n")) {
    if (Date.now() > deadline) throw new Error(`the download did not arrive at ${local}`);
    await new Promise((done) => setTimeout(done, 200));
  }
  rmSync(local);
  log(`"${file}" selected in the terminal downloaded through the queue to ${local}`);
  // A finished job lets go of its server's files (SSH-204): left in the list, it holds no
  // connection, so the server's next session asks for the password again.
  await page.waitFor("the download done in the queue", `window.__TAURI_INTERNALS__.invoke('transfers_list').then((jobs) => jobs.length > 0 && jobs.every((job) => job.state.kind === 'done'))`);

  await page.typeInTerminal(`cd / && rm -rf "${folder}"`);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);
}

/** SSH-266: beside a terminal, the files panel has a splitter. Dragged to the right, the panel
 *  narrows and the terminal widens (to the right: in a window as narrow as the CI runner's, the
 *  default width is already the most the terminal's minimum leaves); an arrow key moves it back
 *  a step, and a double click puts back the default width. With this machine's list shown too, both lists are wider than their
 *  minimum, and the splitter between them drags. Any server's shell will do. */
async function filesPanelResize(page) {
  const tab = `document.querySelector('.tab-panel:not([hidden])')`;
  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const widths = () =>
    driver.evaluate(`(() => { const t = ${tab}; const w = (s) => t.querySelector(s).getBoundingClientRect().width;
      return { terminal: w('.terminal-host'), files: w('.tab-split > .files') }; })()`);
  /** A drag as the pointer makes one: pressed on `splitter`, moved `by` pixels, let go. */
  const drag = (splitter, by) =>
    driver.evaluate(`(() => { const s = document.querySelector(${JSON.stringify(splitter)}); const b = s.getBoundingClientRect();
      const x = b.left + b.width / 2; const y = b.top + b.height / 2;
      s.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: x, clientY: y }));
      window.dispatchEvent(new PointerEvent('pointermove', { pointerId: 1, clientX: x + ${by} / 2, clientY: y }));
      window.dispatchEvent(new PointerEvent('pointermove', { pointerId: 1, clientX: x + ${by}, clientY: y }));
      window.dispatchEvent(new PointerEvent('pointerup', { pointerId: 1, clientX: x + ${by}, clientY: y }));
      return true; })()`);
  const splitter = await page.mark("the files panel's splitter", `${tab}.querySelector('.files-splitter[role=separator]')`);
  const before = await widths();
  await drag(splitter, 120);
  const dragged = await page.waitFor(
    "the panel narrower and the terminal wider",
    `(() => { const t = ${tab}; const w = (s) => t.querySelector(s).getBoundingClientRect().width;
      const now = { terminal: w('.terminal-host'), files: w('.tab-split > .files') };
      return now.files < ${before.files} - 100 && now.terminal > ${before.terminal} + 100 && now; })()`,
  );
  log(`the files panel's splitter dragged: panel ${Math.round(before.files)} → ${Math.round(dragged.files)} px, terminal ${Math.round(before.terminal)} → ${Math.round(dragged.terminal)} px`);
  await driver.pressKey(splitter, "ArrowLeft");
  await page.waitFor("the panel a step wider from the keyboard", `${tab}.querySelector('.tab-split > .files').getBoundingClientRect().width > ${dragged.files} + 10`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(splitter)}).dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true)`);
  await page.waitFor("the panel back at its default width", `Math.abs(${tab}.querySelector('.tab-split > .files').getBoundingClientRect().width - ${before.files}) < 2`);

  // Both lists: each wider than its minimum at the default width, and their splitter drags.
  const localToggle = await page.mark("the local pane's button", `${explorer()}.querySelector('.files-local-toggle')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await page.waitFor("the local pane", `(${explorer()}.querySelector('.files-local .files-path')?.value ?? '') !== ''`);
  const lists = () =>
    driver.evaluate(`(() => { const e = ${explorer()}; const w = (s) => e.querySelector(s).getBoundingClientRect().width;
      return { local: w('.files-local'), remote: w('.files-remote'), min: parseFloat(getComputedStyle(e).getPropertyValue('--files-list-min-w')) }; })()`);
  const two = await lists();
  if (!(two.min > 0 && two.local > two.min && two.remote > two.min)) throw new Error(`a list is not wider than its minimum: ${JSON.stringify(two)}`);
  const between = await page.mark("the lists' splitter", `${explorer()}.querySelector('.files-sides-splitter[role=separator]')`);
  await drag(between, 30);
  await page.waitFor("this machine's list wider", `${explorer()}.querySelector('.files-local').getBoundingClientRect().width > ${two.local} + 20`);
  log(`both lists shown: ${Math.round(two.local)} and ${Math.round(two.remote)} px, each over its ${two.min} px minimum; their splitter drags`);
  await page.shot("05hb-files-panel-resized");
  // Left as they were, for the steps after.
  await driver.evaluate(`(document.querySelector(${JSON.stringify(between)}).dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true)`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);
}

/** SSH-298 (FILE-2): a letter typed in a file list goes to the first entry, in the list's
 *  order, whose name starts with it, as in WinSCP: the server's explorer at its root, and this
 *  computer's list beside it. The list keeps the focus, says the entry as its active
 *  descendant (what a screen reader reads), and shows it. The letter is one whose first entry
 *  is not the row already selected, so the selection has to move. Only where the server's
 *  shell is sh: its root is a Unix one, with folders of several letters. */
async function filesTypeAhead(page) {
  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const bar = await page.mark("the path bar", `${explorer()}.querySelector('.files-path')`);
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(bar)});
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, '/');
    e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await driver.pressEnter(bar);
  await page.waitFor("the root in the explorer", `${explorer()}.querySelector('.files-path').value === '/' && [...${explorer()}.querySelectorAll('.files-remote .files-row')].some((r) => r.textContent.trim().startsWith('tmp'))`);
  await typeAheadIn(page, `${explorer()}.querySelector('.files-remote .files-list')`, "the server's list", true);

  const localToggle = await page.mark("the local pane's button", `${explorer()}.querySelector('.files-local-toggle')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await page.waitFor("this computer's files listed", `${explorer()}.querySelectorAll('.files-local .files-row').length > 0`);
  await typeAheadIn(page, `${explorer()}.querySelector('.files-local .files-list')`, "this computer's list", false);
  await page.shot("05hc-files-type-ahead");
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);
}

/** FILE-11 and FILE-4: with this computer's files beside the server's, the two folders are
 *  compared and synchronised to the server: nothing is chosen at first, what would be deleted
 *  is listed only once asked for, an entry left out is left alone, and comparing again shows
 *  only what was left out. Then a file dragged where one is already is saved under another
 *  name. Only where the server's shell is sh, which prepares and reads the folder. */
async function foldersSynchronised(page) {
  const remote = `/tmp/smoke-sync-${process.pid}`;
  const local = join(dirs.top, "sync");
  mkdirSync(join(local, "sub"), { recursive: true });
  writeFileSync(join(local, "changed.txt"), "changed here\n");
  writeFileSync(join(local, "left-out.txt"), "stays here\n");
  writeFileSync(join(local, "sub", "deep.txt"), "deep\n");
  await page.typeInTerminal(`mkdir -p ${remote} && cd ${remote} && echo old > changed.txt && echo gone > gone.txt && echo sync-ready`);
  await page.waitForTerminal("sync-ready");
  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const localToggle = await page.mark("the local pane's button", `${explorer()}.querySelector('.files-local-toggle')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await page.waitFor("the local pane", `(${explorer()}.querySelector('.files-local .files-path')?.value ?? '') !== ''`);
  /** Writes `folder` in the path bar found by `bar`, and waits for `file` to be listed there. */
  const goTo = async (bar, folder, file) => {
    await driver.evaluate(`(() => { const e = ${bar}; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(folder)});
      e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await driver.evaluate(`(${bar}.form.requestSubmit(), true)`);
    await page.waitFor(`${folder} listed`, `[...${explorer()}.querySelectorAll('.files-name')].some((n) => n.textContent === ${JSON.stringify(file)})`);
  };
  await goTo(`${explorer()}.querySelector('.files-local .files-path')`, local, "left-out.txt");
  await goTo(`${explorer()}.querySelector(':scope > .files-bar .files-path')`, remote, "gone.txt");

  const dialog = `document.querySelector('dialog[open] .compare')`;
  const press = async (what, find) => {
    const button = await page.mark(what, find);
    await driver.evaluate(`(document.querySelector(${JSON.stringify(button)}).click(), true)`);
  };
  const compare = async () => {
    await press("Compare the two folders", `[...${explorer()}.querySelectorAll('.files-bar button')].find((b) => b.getAttribute('aria-label') === 'Compare the two folders…' && !b.disabled)`);
    await page.waitFor("the comparison", `!!${dialog}`);
  };
  /** Each row shown, as "name: what is done with it". */
  const rows = `[...${dialog}.querySelectorAll('.compare-row')].map((r) => r.querySelector('.files-name').textContent + ': ' + (r.querySelector('.compare-does')?.textContent ?? r.querySelector('.compare-why')?.textContent))`;
  const shows = (what, expected) => page.waitFor(what, `JSON.stringify(${rows}) === ${JSON.stringify(JSON.stringify(expected))}`);
  const startButton = `[...document.querySelectorAll('dialog[open] .dialog-actions button')].find((b) => b.textContent.trim() === 'Synchronise')`;
  await compare();
  await shows("the differences, with nothing chosen", ["changed.txt: ", "gone.txt: ", "left-out.txt: ", "sub: ", "deep.txt: "]);
  if (!(await driver.evaluate(`${startButton}.disabled`))) throw new Error("a synchronisation could start before a direction was chosen");
  await press("To the server", `[...${dialog}.querySelectorAll('[role=radio]')].find((b) => b.textContent.trim() === 'To the server')`);
  await shows("what goes to the server, deleting nothing", ["changed.txt: Replace", "gone.txt: ", "left-out.txt: Copy", "sub: Create", "deep.txt: Copy"]);
  await press("the deletions", `${dialog}.querySelector('.compare-choice .checkbox')`);
  await shows("what would be deleted", ["changed.txt: Replace", "gone.txt: Delete", "left-out.txt: Copy", "sub: Create", "deep.txt: Copy"]);
  await press("the box of left-out.txt", `[...${dialog}.querySelectorAll('.compare-row')].find((r) => r.querySelector('.files-name').textContent === 'left-out.txt')?.querySelector('.checkbox')`);
  await shows("one entry left out", ["changed.txt: Replace", "gone.txt: Delete", "left-out.txt: Left out", "sub: Create", "deep.txt: Copy"]);
  await page.shot("05hd-compare");
  await page.accessible("the two folders compared");
  await press("Synchronise", `(${startButton}.disabled ? null : ${startButton})`);
  await page.waitFor("the synchronisation done in the queue", `window.__TAURI_INTERNALS__.invoke('transfers_list').then((jobs) => jobs.some((job) => job.sync && job.state.kind === 'done' && job.state.files === 2 && job.state.sync.deleted === 1 && job.state.sync.skipped === 0))`);
  await page.waitFor("the server's folder listed again", `!${dialog} && ![...${explorer()}.querySelectorAll('.files-remote .files-name')].some((n) => n.textContent === 'gone.txt') && [...${explorer()}.querySelectorAll('.files-remote .files-name')].some((n) => n.textContent === 'sub')`);
  await page.typeInTerminal("clear; cat changed.txt sub/deep.txt; ls | tr '\\n' ,");
  await page.waitForTerminal("changed here");
  await page.waitFor("only what was listed on the server", `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => r.textContent.trim().startsWith('changed.txt,sub,'))`);
  await compare();
  await shows("only what was left out, compared again", ["left-out.txt: "]);
  await press("Cancel", `[...document.querySelectorAll('dialog[open] .dialog-actions button')].find((b) => b.textContent.trim() === 'Cancel')`);
  log("two folders compared and synchronised to the server: one entry left out, one deleted because it was asked, no differences left");

  // The same file again, over the one just copied: saved beside it.
  await driver.evaluate(`(() => { const e = ${explorer()}; const row = [...e.querySelectorAll('.files-local .files-row')].find((r) => r.querySelector('.files-name')?.textContent === 'changed.txt');
    const a = row.getBoundingClientRect(); const b = e.querySelector('.files-remote .files-list').getBoundingClientRect();
    const at = { clientX: b.left + b.width / 2, clientY: b.bottom - 8 };
    row.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: a.left + 20, clientY: a.top + a.height / 2 }));
    window.dispatchEvent(new PointerEvent('pointermove', at)); window.dispatchEvent(new PointerEvent('pointerup', at)); return true; })()`);
  await page.waitFor("the choices for a file already there", `['Replace', 'Replace if newer', 'Keep both', 'Continue the partial file', 'Skip what exists'].every((text) => [...document.querySelectorAll('dialog[open] button')].some((b) => b.textContent.trim() === text))`);
  await page.shot("05he-already-there");
  await press("Keep both", `[...document.querySelectorAll('dialog[open] button')].find((b) => b.textContent.trim() === 'Keep both')`);
  await page.waitFor("the file saved under another name", `[...${explorer()}.querySelectorAll('.files-remote .files-name')].some((n) => n.textContent === 'changed (2).txt')`);
  log("a file already on the server uploaded beside it, as changed (2).txt");

  await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('transfers_clear_finished')`);
  await page.typeInTerminal(`cd / && rm -rf ${remote}`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);
}

/** SSH-357 (FILE-3, WORK-7): with the keyboard alone, a file and then a folder of this computer
 *  uploaded into the empty folder the server's side shows, each from its row's menu (Shift+F10)
 *  in this computer's list. "Upload files…" and "Upload a folder…" open the system's dialog,
 *  which no test may show: only that the server's menu has them is checked. Only where the
 *  server's shell is sh, which prepares and reads the folder. */
async function filesUploadedByKeyboard(page) {
  const remote = `/tmp/smoke-upload-${process.pid}`;
  const local = join(dirs.top, "upload");
  mkdirSync(join(local, "folder-by-key"), { recursive: true });
  writeFileSync(join(local, "alone.txt"), "by the keyboard\n");
  writeFileSync(join(local, "folder-by-key", "inside.txt"), "inside it\n");
  await page.typeInTerminal(`mkdir -p ${remote} && echo upload-made-$((6*7))`);
  await page.waitForTerminal("upload-made-42");
  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  const localToggle = await page.mark("the local pane's button", `${explorer()}.querySelector('.files-local-toggle')`);
  await driver.pressEnter(localToggle);
  await page.waitFor("the local pane", `(${explorer()}.querySelector('.files-local .files-path')?.value ?? '') !== ''`);
  const goTo = async (bar, folder) => {
    const field = await page.mark("the path bar", bar);
    await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(field)});
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(folder)});
      e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await driver.pressEnter(field);
  };
  await goTo(`${explorer()}.querySelector(':scope > .files-bar .files-path')`, remote);
  await page.waitFor("the server's folder, empty", `${explorer()}.querySelector('.files-remote .files-list').dataset.folder === ${JSON.stringify(remote)} && !!${explorer()}.querySelector('.files-remote .files-empty')`);
  await goTo(`${explorer()}.querySelector('.files-local .files-path')`, local);
  await page.waitFor("this computer's folder", `[...${explorer()}.querySelectorAll('.files-local .files-name')].some((n) => n.textContent === 'alone.txt')`);

  const focused = `document.activeElement?.getAttribute('role') === 'menuitem' ? document.activeElement : null`;
  const list = await page.mark("this computer's list", `${explorer()}.querySelector('.files-local .files-list')`);
  // Folders are listed first.
  for (const [key, name] of [["End", "alone.txt"], ["Home", "folder-by-key"]]) {
    await driver.pressKey(list, key);
    await page.waitFor(`${name} selected`, `${explorer()}.querySelector('.files-local .files-row-selected .files-name')?.textContent === ${JSON.stringify(name)}`);
    await driver.pressKey(list, "F10", { shift: true });
    const item = await page.mark(`the menu of ${name}, its upload in focus`, focused);
    const says = await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).textContent`);
    if (says !== `Upload to ${remote}`) throw new Error(`the menu of ${name} says ${JSON.stringify(says)}`);
    if (name === "alone.txt") await page.shot("05hf-upload-by-keyboard");
    await driver.pressEnter(item);
    await page.waitFor(`${name} on the server`, `[...${explorer()}.querySelectorAll('.files-remote .files-name')].some((n) => n.textContent === ${JSON.stringify(name)})`);
  }
  await transfersDone(page, remote);

  // The server's own menu, opened by the keyboard on the folder just uploaded.
  const server = await page.mark("the server's list", `${explorer()}.querySelector('.files-remote .files-list')`);
  await driver.pressKey(server, "F10", { shift: true });
  await page.waitFor("the uploads in the server's menu", `['Upload files…', 'Upload a folder…'].every((text) => [...document.querySelectorAll('[role=menuitem][aria-disabled=false]')].some((e) => e.textContent.trim() === text))`);
  await page.shot("05hg-upload-menu");
  await page.accessible("the server's files' menu");
  await driver.evaluate(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
  await page.waitFor("the menu closed", `!document.querySelector('[role=menu]')`);

  await page.typeInTerminal(`clear; cat ${remote}/alone.txt ${remote}/folder-by-key/inside.txt; cd / && rm -rf ${remote}`);
  await page.waitForTerminal("by the keyboard");
  await page.waitForTerminal("inside it");
  await driver.pressEnter(localToggle);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);
  log("a file and a folder uploaded into an empty folder with the keyboard alone, from this computer's list");
}

/** Types in the file list `list` (an expression) a letter whose first entry is not the one
 *  selected, and checks that it is selected, shown and announced. A list with no such letter
 *  fails when `required`, and is only logged otherwise (this computer's home may be nearly
 *  empty on a runner). */
async function typeAheadIn(page, list, what, required) {
  const listed = await driver.evaluate(`(() => { const l = ${list};
    const rows = [...l.querySelectorAll('.files-row')].sort((a, b) => parseFloat(a.style.top) - parseFloat(b.style.top));
    return { names: rows.map((r) => r.querySelector('.files-name').textContent), selected: rows.findIndex((r) => r.getAttribute('aria-selected') === 'true') }; })()`);
  // Only the rows in view are drawn: a list longer than its view is checked among those.
  const { names, selected } = listed;
  const letters = [...new Set(names.map((name) => name.charAt(0).toLowerCase()).filter((one) => /^[a-z]$/.test(one)))];
  const letter = letters.find((one) => names.findIndex((name) => name.toLowerCase().startsWith(one)) !== selected);
  if (letter === undefined) {
    if (required) throw new Error(`${what} has no letter whose first entry is not the one selected: ${JSON.stringify(names)}`);
    log(`${what} not typed in: none of its entries' letters moves the selection (${names.length} entries)`);
    return;
  }
  const expected = names.find((name) => name.toLowerCase().startsWith(letter));
  const marked = await page.mark(what, list);
  await driver.pressCharacter(marked, letter);
  const got = await page.waitFor(
    `"${letter}" typed in ${what} selecting "${expected}"`,
    `(() => { const l = document.querySelector(${JSON.stringify(marked)});
      const row = l.querySelector('.files-row[aria-selected=true]');
      if (!row || row.querySelector('.files-name').textContent !== ${JSON.stringify(expected)}) return false;
      const r = row.getBoundingClientRect(); const v = l.getBoundingClientRect();
      return document.activeElement === l && l.getAttribute('aria-activedescendant') === row.id && r.top >= v.top - 1 && r.bottom <= v.bottom + 1 && row.id; })()`,
  );
  log(`"${letter}" typed in ${what} selected "${expected}" (${got}), the first of its ${names.length} entries that starts with it, announced and shown`);
}

/** SSH-369: the focus given to every control of `root` (an expression), forth and back, and none
 *  with a part of its ring cut by a box around it, whichever way the focus scrolled there. WebKitGTK
 *  scrolls to what has the focus with the next frame, not at once: each is looked at after one. */
async function ringsWhole(page, what, root) {
  const seen = await driver.evaluate(`(async () => { const cut = []; let rings = 0; let scrolled = 0; const root = ${root};
    const drawn = () => new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    const all = [...root.querySelectorAll('button, input, select, textarea, a[href], [tabindex]')];
    for (const e of [...all, ...all.toReversed()]) {
      if (e.disabled || e.offsetParent === null) continue;
      e.focus({ focusVisible: true });
      await drawn();
      const s = getComputedStyle(e);
      if (document.activeElement !== e || s.outlineStyle !== 'solid') continue;
      rings += 1;
      const out = parseFloat(s.outlineOffset) + parseFloat(s.outlineWidth); const b = e.getBoundingClientRect();
      for (let box = e.parentElement; box && box !== document.body; box = box.parentElement) {
        if (getComputedStyle(box).overflowY === 'visible') continue;
        const r = box.getBoundingClientRect(); const left = r.left + box.clientLeft; const top = r.top + box.clientTop;
        scrolled = Math.max(scrolled, box.scrollTop);
        const lost = Math.max(left - (b.left - out), top - (b.top - out), b.right + out - (left + box.clientWidth), b.bottom + out - (top + box.clientHeight));
        if (lost > 0.6) cut.push((e.getAttribute('aria-label') ?? (e.textContent.trim() || e.className)).slice(0, 40) + ': ' + lost.toFixed(1) + ' px by ' + box.className);
      }
    }
    return { controls: all.length, rings, scrolled, cut }; })()`);
  if (seen.rings === 0 || seen.scrolled === 0) throw new Error(`${what}: no ring seen, or nothing scrolled, so the step checks nothing: ${JSON.stringify(seen)}`);
  if (seen.cut.length > 0) throw new Error(`focus rings cut in ${what}: ${JSON.stringify(seen.cut.slice(0, 6))}, ${seen.cut.length} in all`);
  log(`${what}: the ${seen.rings} focus rings are seen whole`);
}

/** SSH-369: the pages and the list that scroll show whole the focus ring of each control. */
async function ringsWhereItScrolls(page) {
  const names = Array.from({ length: 14 }, (_, n) => `rings-${String(n + 1).padStart(2, "0")}`);
  const file = (name) => join(dirs.personal, "servers", `${name}.toml`);
  const TREE = `[...document.querySelectorAll('.connection-tree .connection-name')].map((e) => e.textContent)`;
  const DIALOG = `document.querySelector('dialog[open]')`;
  const close = async () => {
    await driver.evaluate(`(${DIALOG}.dispatchEvent(new Event('cancel', { cancelable: true })), true)`);
    await page.waitFor("the dialog closed", `!${DIALOG}`);
  };
  try {
    for (const name of names) writeFileSync(file(name), 'schema_version = 1\nhost = "smoke-rings.invalid"\n');
    await page.waitFor("the step's servers in the tree", `${JSON.stringify(names)}.every((name) => ${TREE}.includes(name))`, 10_000);

    await page.clickButton("Settings", { label: true });
    for (const category of ["Terminal", "Shortcuts"]) {
      await page.act(category, `[...document.querySelectorAll('.settings-nav-item')].find((e) => e.textContent.trim() === '${category}')`, "(e) => e.click()");
      await page.waitFor(`Settings' ${category}`, `document.querySelector('.settings-content h3')?.textContent.trim() === '${category}'`);
      await ringsWhole(page, `Settings' ${category}`, `document.querySelector('.settings-content')`);
    }
    await close();

    await driver.evaluate(
      `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
    );
    await page.waitForDialog("Show all commands");
    await page.act("the runner", `[...document.querySelectorAll('.palette-item')].find((e) => e.textContent.startsWith('Run a command on several servers'))`, "(e) => e.click()");
    await page.waitFor("the runner's servers", `document.querySelectorAll('.runner-server').length >= ${names.length}`);
    await ringsWhole(page, "the command runner", DIALOG);
    await close();

    await openMcpPage(page, "Security");
    await page.waitFor("the step's servers in the agents' page", `${JSON.stringify(names)}.every((name) => document.querySelector('#agents-panel').innerText.includes(name))`, 10_000);
    await ringsWhole(page, "the agents' page", `document.querySelector('#agents-panel')`);
    await leaveMcpPage(page);
  } finally {
    for (const name of names) rmSync(file(name), { force: true });
  }
  await page.waitFor("the step's servers gone from the tree", `!${TREE}.some((name) => name.startsWith('rings-'))`, 10_000);
}

/** SSH-277: the files panel beside a terminal closes from the × at the end of its own bar,
 *  named "Hide files" as the tab's menu's item: the panel goes, the terminal takes its whole
 *  width back and the keys, and the files shown again keep the width last dragged (SSH-266).
 *  The button is focused and clicked, as a person's click does in WebView2 and WebKitGTK. Any
 *  server's shell will do. */
async function filesPanelClose(page) {
  const tab = `document.querySelector('.tab-panel:not([hidden])')`;
  const terminalWidth = () => driver.evaluate(`${tab}.querySelector('.terminal-host').getBoundingClientRect().width`);
  const alone = await terminalWidth();
  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  // A width of the person's own, for the panel shown again.
  const splitter = await page.mark("the files panel's splitter", `${tab}.querySelector('.files-splitter[role=separator]')`);
  const panel = `${tab}.querySelector('.tab-split > .files').getBoundingClientRect().width`;
  const usual = await driver.evaluate(panel);
  await driver.pressKey(splitter, "ArrowRight");
  await driver.pressKey(splitter, "ArrowRight");
  const chosen = await page.waitFor("the panel narrower from the keyboard", `(() => { const w = ${panel}; return w < ${usual} - 10 && w; })()`);
  const close = await page.mark(
    "the panel's Hide files button",
    `[...${explorer()}.querySelectorAll('.files-bar button')].find((b) => b.getAttribute('aria-label') === 'Hide files' && b.title === 'Hide files')`,
  );
  const last = await driver.evaluate(`[...${explorer()}.querySelectorAll('.files-bar > *')].at(-1) === document.querySelector(${JSON.stringify(close)})`);
  if (!last) throw new Error("the panel's Hide files button is not at the end of its bar");
  // SSH-369: the bar's last buttons reach the pane's edge when it is narrow, which would cut a ring
  // drawn around them.
  const around = await driver.evaluate(`[...${explorer()}.querySelectorAll('.files-bar .icon-button:not(:disabled)')].filter((b) => { b.focus({ focusVisible: true });
    const s = getComputedStyle(b); return s.outlineStyle !== 'solid' || parseFloat(s.outlineOffset) + parseFloat(s.outlineWidth) > 0; }).map((b) => b.getAttribute('aria-label') + ' (' + getComputedStyle(b).outline + ')')`);
  if (around.length > 0) throw new Error(`focus rings not drawn inside the buttons of the panel's bar: ${around.join(", ")}`);
  await page.shot("05hc-files-panel-close");
  await driver.evaluate(`(() => { const b = document.querySelector(${JSON.stringify(close)}); b.focus(); b.click(); return true; })()`);
  await page.waitFor("the explorer hidden", `!${explorer()}`);
  await page.waitFor(
    "the terminal focused",
    `document.activeElement?.classList.contains('xterm-helper-textarea') && ${tab}.contains(document.activeElement)`,
  );
  await page.waitFor("the terminal at its whole width again", `Math.abs(${tab}.querySelector('.terminal-host').getBoundingClientRect().width - ${alone}) < 2`);
  log(`the panel's own Hide files closed it: the terminal has the focus and its ${Math.round(alone)} px back`);

  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer shown again", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  await page.waitFor("the panel at the width last chosen", `Math.abs(${panel} - ${chosen}) < 2`);
  log(`shown again from the tab's menu, the panel keeps its ${Math.round(chosen)} px`);
  // Left as they were, for the steps after.
  const again = await page.mark("the files panel's splitter", `${tab}.querySelector('.files-splitter[role=separator]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(again)}).dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true)`);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);
}

/** SSH-407 (SSH-49): opens the search bar of the terminal in `pane` (an expression) and checks that it
 *  is over the terminal: as wide as it, with every control inside, and the terminal keeps its place
 *  and its width and loses the bar's height alone, its rows fitted to what is left. `meanwhile` runs
 *  while it is open, given the check and the bar's field. Escape closes it: the terminal has its
 *  height back, and the focus. `what` says when. */
async function searchOverTerminal(page, what, { pane = `document.querySelector('.tab-panel:not([hidden])')`, menu = false, meanwhile = async () => {} } = {}) {
  const HOST = `${pane}.querySelector('.terminal-host')`;
  const BAR = `${pane}.querySelector('.terminal-search')`;
  const box = "((e) => { const b = e.getBoundingClientRect(); return { left: b.left, right: b.right, top: b.top, bottom: b.bottom }; })";
  const before = await driver.evaluate(`${box}(${HOST})`);
  if (menu) {
    await page.openMenu("the terminal", HOST);
    await page.act("the terminal's menu's Search…", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === 'Search…')`, "(e) => e.click()");
  } else {
    await page.act(
      "the terminal's input",
      `${HOST}.querySelector('.xterm-helper-textarea')`,
      "(e) => { e.focus(); e.dispatchEvent(new KeyboardEvent('keydown', { key: 'F', code: 'KeyF', keyCode: 70, ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true })); }",
    );
  }
  const field = await page.mark(`the search's field ${what}`, `${BAR}?.querySelector('input[type=search]')`);
  await page.waitFor(`the focus in the search's field ${what}`, `document.activeElement === document.querySelector(${JSON.stringify(field)})`);
  /** That the bar is over the terminal, both in the `room` the terminal had alone. */
  const over = async (room = before) => {
    const now = `(() => { const bar = ${BAR}; const at = ${box}(bar); const terminal = ${box}(${HOST}); const rows = ${box}(${HOST}.querySelector('.xterm-screen'));
      const room = ${JSON.stringify(room)}; const same = (a, b) => Math.abs(a - b) < 1.5;
      const out = [...bar.querySelectorAll('input, label, button, [role=status]')].filter((e) => { const b = e.getBoundingClientRect();
        return b.left < at.left - 1 || b.right > at.right + 1 || b.top < at.top - 1 || b.bottom > at.bottom + 1 || e.scrollWidth > e.clientWidth + 1 && !e.matches('input'); }).map((e) => e.getAttribute('aria-label') ?? e.textContent);
      return { right: same(at.left, room.left) && same(at.right, room.right) && same(at.top, room.top) && same(terminal.top, at.bottom)
          && same(terminal.left, room.left) && same(terminal.right, room.right) && same(terminal.bottom, room.bottom)
          && rows.bottom <= terminal.bottom + 1 && rows.right <= terminal.right + 1 && out.length === 0,
        bar: at, terminal, rows, room, out }; })()`;
    try {
      return await page.waitFor("the search bar over its terminal", `((now) => now.right && now)(${now})`, 5_000);
    } catch {
      throw new Error(`the search bar is not over its terminal, as wide as it, ${what}: ${JSON.stringify(await driver.evaluate(now))}`);
    }
  };
  const { bar, terminal } = await over();
  await meanwhile(over, field);
  await driver.pressKey(field, "Escape");
  await page.waitFor(`the search closed ${what}, and the focus back in its terminal`, `!${BAR} && document.activeElement === ${HOST}.querySelector('.xterm-helper-textarea')`);
  await page.waitFor("the terminal's height again", `Math.abs(${HOST}.getBoundingClientRect().top - ${before.top}) < 1.5`);
  log(`the search bar is over its terminal ${what}: ${Math.round(bar.right - bar.left)} × ${Math.round(bar.bottom - bar.top)} px over ${Math.round(terminal.right - terminal.left)} px`);
}

/** SSH-407: the search bar is over its terminal, and as wide as it, in a session alone, with its
 *  files beside it, and in each pane of a split with a local shell, where the narrowest window's bar
 *  still holds its controls, in both languages. With the files beside it, the splitter still moves
 *  and files over the terminal are still told where they go. The containers' step checks it beside
 *  them. */
async function searchBar(page) {
  const tab = `document.querySelector('.tab-panel:not([hidden])')`;
  await searchOverTerminal(page, "in a session alone, from its menu", { menu: true, meanwhile: () => page.shot("05hf-search-bar") });

  await tabMenu(page, "Smoke password", "Show files");
  await page.waitFor("the explorer beside the terminal", `${explorer()}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
  await searchOverTerminal(page, "with its files beside it", {
    meanwhile: async (over) => {
      await page.shot("05hg-search-bar-files");
      const wide = () => driver.evaluate(`(({ left, right, bottom }) => ({ left, right, bottom, top: ${tab}.querySelector('.terminal-search').getBoundingClientRect().top }))(${tab}.querySelector('.terminal-host').getBoundingClientRect().toJSON())`);
      const usual = await wide();
      const splitter = await page.mark("the files panel's splitter", `${tab}.querySelector('.files-splitter[role=separator]')`);
      await driver.pressKey(splitter, "ArrowRight");
      await page.waitFor("the terminal a step wider", `${tab}.querySelector('.terminal-host').getBoundingClientRect().right > ${usual.right} + 10`);
      await over(await wide());
      await driver.evaluate(`(document.querySelector(${JSON.stringify(splitter)}).dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true)`);
      await page.waitFor("the terminal at its usual width", `Math.abs(${tab}.querySelector('.terminal-host').getBoundingClientRect().right - ${usual.right}) < 2`);
      if ((await dragOntoTerminal([join(here, "run.mjs")], { drop: false })) === "") throw new Error("files over the terminal under its search bar are not told where they go");
    },
  });
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${explorer()}`);

  await fromPalette(page, "Local shell beside the pane");
  await page.waitFor("the local shell's pane beside the remote one", terminalsThere(2));
  const panes = [["the server's pane", 0], ["the local shell's pane", 1]];
  const each = async (when) => {
    for (const [name, n] of panes) {
      await searchOverTerminal(page, `in ${name}${when}`, {
        pane: `document.querySelectorAll('.tab-panel:not([hidden]) .pane')[${n}]`,
        // Saying that nothing matches takes no more room: the terminal is not resized as one types.
        meanwhile: async (over, field) => {
          const { bar } = await over();
          await driver.typeInto(field, "no-such-text");
          await page.waitFor("nothing matches", `document.querySelector('.terminal-search [role=status]').textContent !== ''`);
          const said = await over();
          if (said.bar.bottom !== bar.bottom) throw new Error(`the search bar in ${name}${when} is ${said.bar.bottom - bar.bottom} px taller once nothing matches`);
          await page.shot(`05hh-search-bar-pane-${n + 1}${when.replace(/\W+/g, "-")}`);
        },
      });
    }
  };
  const before = await driver.windowSize();
  try {
    await each("");
    if (!(await driver.viewport({ width: 900, height: 600 }))) await driver.resizeWindow(900, 600);
    await page.waitFor("a page 900 px wide", "Math.abs(innerWidth - 900) < 20");
    for (const language of ["en", "es"]) {
      await saveSettings({ language });
      await page.waitFor(`the window in "${language}"`, `document.documentElement.lang.startsWith(${JSON.stringify(language)})`);
      await each(` at 900 × 600 in "${language}"`);
    }
  } finally {
    await saveSettings({ language: "en" });
    if (!(await driver.viewport(null)) && before) await driver.resizeWindow(before.width, before.height);
  }
  await page.waitFor("the window's own size again", "innerWidth !== 900");
  await pressCtrlShift("W");
  await page.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
  await page.act("the confirmation's action", `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`, "(e) => e.click()");
  await page.waitFor("the remote pane alone again", terminalsThere(1));
}

/** That every files panel's bar of the tab in front holds its controls: each in sight, under the
 *  pointer and with room for its text, and no box around the bars slid. `what` says when. */
async function filesBarsRight(page, what) {
  // The bar takes a frame to change, and WebKitGTK scrolls to the focus with the next one.
  await driver.evaluate(`new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => done(true)))))`);
  const wrong = await driver.evaluate(`(() => { const wrong = [];
    for (const bar of document.querySelectorAll('.tab-panel:not([hidden]) .files-bar')) {
      const r = bar.getBoundingClientRect(); const p = bar.closest('.pane-body').getBoundingClientRect();
      for (const e of bar.querySelectorAll('button, input')) {
        const b = e.getBoundingClientRect(); const s = getComputedStyle(e);
        const name = e.getAttribute('aria-label') ?? e.closest('label')?.textContent ?? e.className;
        const out = Math.max(b.right - Math.min(r.right, p.right), Math.max(r.left, p.left) - b.left);
        if (out > 0.6) wrong.push(name + ' is ' + out.toFixed(1) + ' px out');
        else if (e.matches('.files-path') && b.width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) < 3) wrong.push(name + ' has no room for its text');
        else { const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); if (!at || !(e.contains(at) || at.contains(e))) wrong.push(name + ' is covered'); }
      }
      for (let box = bar; box; box = box.parentElement) if (box.scrollLeft !== 0) wrong.push(box.className + ' slid ' + box.scrollLeft + ' px');
    }
    return wrong; })()`);
  if (wrong.length > 0) throw new Error(`the files panel's bar, ${what}: ${wrong.join("; ")}`);
}

/** Tab from the first control of the files panel's `bar`, an expression, to its last, and Shift+Tab
 *  back: each control has the focus in turn, and every bar is right all along. */
async function tabThroughFilesBar(page, bar, what) {
  const CONTROLS = `[...${bar}.querySelectorAll(':is(button, input):not(:disabled)')]`;
  const all = await driver.evaluate(`${CONTROLS}.length`);
  await driver.evaluate(`(${CONTROLS}[0].focus(), true)`);
  for (const shift of [false, true]) {
    for (let i = 1; i < all; i += 1) {
      await driver.pressKey(await page.mark("what has the focus", "document.activeElement"), "Tab", { shift });
      await filesBarsRight(page, `${what}, ${shift ? "Shift+Tab" : "Tab"} pressed ${i} times`);
    }
    const there = await driver.evaluate(`${CONTROLS}.indexOf(document.activeElement)`);
    if (there !== (shift ? 0 : all - 1)) throw new Error(`${what}: ${shift ? "Shift+Tab" : "Tab"} left the focus on the bar's control ${there + 1} of ${all}`);
  }
}

/** SSH-380: at the window's least size the bar of the files panel shows its two tick boxes as icon
 *  buttons, and holds every control: each in sight, under the pointer and reached with Tab and
 *  Shift+Tab, which never slide the pane over the terminal's text. In English and Spanish, with and
 *  without this computer's files. Where the bar is wide it keeps the tick boxes, each as it was, and
 *  the focus stays on one while the bar changes. Any server's shell will do. */
async function filesBarHoldsItsControls(page) {
  const E = explorer();
  const wide = { width: 1280, height: 800 };
  const least = { width: 900, height: 600 };
  const before = await driver.windowSize();
  const sized = async ({ width, height }) => {
    if (!(await driver.viewport({ width, height }))) await driver.resizeWindow(width, height);
    await page.waitFor(`a page ${width} px wide`, `Math.abs(innerWidth - ${width}) < 20`);
  };
  const right = (what) => filesBarsRight(page, what);
  const tabThrough = (what) => tabThroughFilesBar(page, `${E}.querySelector(':scope > .files-bar')`, what);
  const HIDDEN = `${E}.querySelector(':scope > .files-bar .files-hidden')`;
  const FOLLOW = `${E}.querySelector(':scope > .files-bar .files-follow')`;
  const ticks = (e) => `${e}?.querySelector('input[type=checkbox]')`;
  const icon = (e) => `(${e}?.matches('button.icon-button[aria-pressed]') ? ${e} : null)`;
  const localToggle = `${E}.querySelector('.files-local-toggle')`;
  // The side panel takes its room too: a step before may have left it hidden.
  const SIDE = `document.querySelector('.activity-button[aria-pressed=true]')`;
  const connections = () => page.act("the side panel's button", `[...document.querySelectorAll('.activity-button')].find((b) => b.getAttribute('aria-label') === 'Connections')`, "(e) => e.click()");
  const sideHidden = !(await driver.evaluate(`!!${SIDE}`));
  if (sideHidden) {
    await connections();
    await page.waitFor("the side panel", `!!${SIDE}`);
  }
  try {
    await sized(least);
    await tabMenu(page, "Smoke password", "Show files");
    await page.waitFor("the explorer beside the terminal", `${E}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
    for (const [language, hidden, follow] of [["en", "Hidden files", "Follow the terminal"], ["es", "Archivos ocultos", "Seguir al terminal"]]) {
      await saveSettings({ language });
      await page.waitFor(`the bar in "${language}"`, `${HIDDEN}.textContent === ${JSON.stringify(hidden)} || ${HIDDEN}.getAttribute('aria-label') === ${JSON.stringify(hidden)}`);
      for (const local of [false, true]) {
        if (local) {
          await driver.evaluate(`(${localToggle}.click(), true)`);
          await page.waitFor("this computer's files", `(${E}.querySelector('.files-local .files-path')?.value ?? '') !== ''`);
        }
        const what = `in "${language}" at 900 × 600${local ? " with this computer's files" : ""}`;
        await right(what);
        for (const [e, name] of [[HIDDEN, hidden], [FOLLOW, follow]]) {
          const told = await driver.evaluate(`(() => { const e = ${icon(e)}; return e && [e.getAttribute('aria-label'), e.title, e.getAttribute('aria-pressed')]; })()`);
          if (told?.join() !== [name, name, "false"].join()) throw new Error(`${what}: "${name}" is not an icon button with its name, tooltip and state: ${JSON.stringify(told)}`);
        }
        await tabThrough(what);
        await page.shot(`05hd-files-bar-${language}${local ? "-two-lists" : ""}`);
      }
      await driver.evaluate(`(${localToggle}.click(), true)`);
      await page.waitFor("this computer's files hidden", `!${E}.querySelector('.files-local')`);
    }
    await saveSettings({ language: "en" });
    await page.waitFor("the bar in English", `${icon(HIDDEN)}?.title === 'Hidden files'`);
    log("the files panel's bar holds every control at 900 × 600, in both languages, and Tab never slides the pane");

    // On as a button, then as a tick box and a button again, with the focus on it all along.
    await driver.evaluate(`(${HIDDEN}.focus(), ${HIDDEN}.click(), true)`);
    await page.waitFor("the hidden files' button on, marked by a line around it and not by color alone", `${icon(HIDDEN)}?.getAttribute('aria-pressed') === 'true' && getComputedStyle(${HIDDEN}).boxShadow.includes('inset') && getComputedStyle(${FOLLOW}).boxShadow === 'none'`);
    await sized(wide);
    await page.waitFor("the hidden files' tick box, on and with the focus", `${ticks(HIDDEN)}?.checked && document.activeElement === ${ticks(HIDDEN)}`);
    const texts = await driver.evaluate(`[${HIDDEN}, ${FOLLOW}].map((e) => e.innerText.trim()).join()`);
    if (texts !== "Hidden files,Follow the terminal" || (await driver.evaluate(`${ticks(FOLLOW)}.checked`))) throw new Error(`the wide bar's tick boxes are not as they were: ${texts}`);
    await right("wide");
    await sized(least);
    await page.waitFor("the hidden files' button, on and with the focus", `${icon(HIDDEN)}?.getAttribute('aria-pressed') === 'true' && document.activeElement === ${HIDDEN}`);
    await right("narrow again");
    await driver.evaluate(`(${HIDDEN}.click(), true)`);
    await page.waitFor("the hidden files' button off", `${icon(HIDDEN)}?.getAttribute('aria-pressed') === 'false'`);
    log("a tick box of the bar and its icon button are one control: its state and the focus stay as the bar changes");
  } finally {
    await saveSettings({ language: "en" });
    if (!(await driver.viewport(null)) && before) await driver.resizeWindow(before.width, before.height);
  }
  await page.waitFor("the window's own size again", `innerWidth !== 900`);
  await tabMenu(page, "Smoke password", "Hide files");
  await page.waitFor("the explorer hidden", `!${E}`);
  if (sideHidden) {
    await connections();
    await page.waitFor("the side panel hidden again", `!${SIDE}`);
  }
}

/** SSH-385: at the window's least size, with two panes side by side and each one's files shown, what
 *  does not fit in a bar as an icon is in its "…" menu, and nothing is out of the pane. In English
 *  and Spanish: Tab and Shift+Tab go through each bar and slide neither pane; the menu opens with
 *  the pointer and with Enter, stays inside the window, tells what is ticked, and gives the focus
 *  back to "…"; this computer's files, shown from it, have a bar that holds its controls too. The
 *  focus of a control that goes to the menu passes to "…" and comes back with it, and "Hide files"
 *  from the menu leaves it in that pane's terminal. The server's shell must be sh or bash. */
async function filesBarMenuInSplitPanes(page) {
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane')]`;
  const paneFiles = (n) => `${PANES}[${n}]?.querySelector('.files')`;
  const bar = (n, local = false) => `${paneFiles(n)}?.querySelector('${local ? ".files-local" : ":scope >"} .files-bar')`;
  const more = (n, local = false) => `${bar(n, local)}?.querySelector('button[aria-haspopup=menu]')`;
  const before = await driver.windowSize();
  const sized = async ({ width, height }) => {
    if (!(await driver.viewport({ width, height }))) await driver.resizeWindow(width, height);
    await page.waitFor(`a page ${width} px wide`, `Math.abs(innerWidth - ${width}) < 20`);
  };
  const least = { width: 900, height: 600 };
  const wide = { width: 1900, height: 800 };
  const MENU = `document.querySelector('.menu')`;
  const ITEMS = `[...(${MENU}?.querySelectorAll(':scope > [role^=menuitem]') ?? [])]`;
  const item = (name) => `${ITEMS}.find((e) => e.textContent.trim() === ${JSON.stringify(name)})`;
  const menuOpen = async (what) => {
    await page.waitFor(`${what}'s menu, its first item with the focus`, `${ITEMS}.length > 0 && document.activeElement === ${ITEMS}[0]`);
    const wrong = await driver.evaluate(`(() => { const m = ${MENU}.getBoundingClientRect(); return m.left < 0 || m.top < 0 || m.right > innerWidth || m.bottom > innerHeight ? 'the menu leaves the window' : ${ITEMS}.map((e) => { const b = e.getBoundingClientRect(); const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return e.contains(at) ? '' : e.textContent + ' is covered'; }).join(''); })()`);
    if (wrong !== "") throw new Error(`${what}: ${wrong}`);
  };
  const byPointer = async (n, local = false) => {
    await page.act(`pane ${n + 1}'s "…"`, more(n, local), "(e) => (e.focus(), e.click())");
    await menuOpen(`pane ${n + 1}`);
  };
  const byKeyboard = async (n) => {
    await driver.pressEnter(await page.mark(`pane ${n + 1}'s "…"`, more(n)));
    await menuOpen(`pane ${n + 1}`);
  };
  /** Down to the item `name` with the arrows, and Enter. */
  const chooseByKeyboard = async (name) => {
    for (let i = 0; i < 12 && !(await driver.evaluate(`document.activeElement === ${item(name)}`)); i += 1) {
      await driver.pressKey(await page.mark("the menu's focused item", "document.activeElement"), "ArrowDown");
    }
    await driver.pressEnter(await page.mark(`the menu's "${name}", reached with the arrows`, `document.activeElement === ${item(name)} ? document.activeElement : null`));
  };
  const click = (name) => page.act(`the menu's "${name}"`, item(name), "(e) => e.click()");
  const onMore = (n, what) => page.waitFor(`the focus on pane ${n + 1}'s "…" ${what}`, `!${MENU} && document.activeElement === ${more(n)}`);
  const ticked = async (name, on) => {
    const told = await driver.evaluate(`(() => { const e = ${item(name)}; return [e?.getAttribute('role'), e?.getAttribute('aria-checked'), !!e?.querySelector('svg')].join(); })()`);
    if (told !== ["menuitemcheckbox", on, on].join()) throw new Error(`the menu's "${name}" does not say it is ${on ? "ticked" : "not ticked"}: ${told}`);
  };
  const connections = () => page.act("the side panel's button", `[...document.querySelectorAll('.activity-button')].find((b) => b.getAttribute('aria-label') === 'Connections')`, "(e) => e.click()");
  const SIDE = `document.querySelector('.activity-button[aria-pressed=true]')`;
  const sideHidden = !(await driver.evaluate(`!!${SIDE}`));
  if (sideHidden) {
    await connections();
    await page.waitFor("the side panel", `!!${SIDE}`);
  }
  const focusTerminal = (n) => driver.evaluate(`(${PANES}[${n}].querySelector('.xterm-helper-textarea').focus(), true)`);
  try {
    // Shown before the split, the new pane has them too.
    await tabMenu(page, "Smoke password", "Show files");
    await page.waitFor("the files beside the terminal", `${paneFiles(0)}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
    await focusTerminal(0);
    await pressAlt("+", true);
    await page.waitFor("two panes, both connected", `${terminalsThere(2)} && [...document.querySelectorAll('.tab-panel:not([hidden]) .session-status')].filter((s) => s.innerText.includes('Connected')).length === 2`);
    await page.waitFor("the new pane's files", `${paneFiles(1)}?.querySelector('.files-status')?.textContent.includes('Entries: ')`);
    await sized(least);
    for (const [language, words] of [
      ["en", { more: "More", up: "Folder above", newFolder: "New folder…", hidden: "Hidden files", follow: "Follow the terminal", local: "This computer's files", hide: "Hide files" }],
      ["es", { more: "Más", up: "Carpeta superior", newFolder: "Nueva carpeta…", hidden: "Archivos ocultos", follow: "Seguir al terminal", local: "Archivos de este equipo", hide: "Ocultar archivos" }],
    ]) {
      await saveSettings({ language });
      await page.waitFor(`the panel in "${language}"`, `${bar(0)}.querySelector('.files-path').getAttribute('aria-label') === ${JSON.stringify(language === "en" ? "Path" : "Ruta")}`);
      const what = `two panes in "${language}" at 900 × 600`;
      await filesBarsRight(page, what);
      for (const n of [0, 1]) await tabThroughFilesBar(page, bar(n), `${what}, pane ${n + 1}`);
      await page.shot(`05he-files-bar-split-${language}`);
      for (const n of [0, 1]) {
        const told = await driver.evaluate(`(() => { const e = ${more(n)}; return e && [e.getAttribute('aria-label'), e.title, e.getAttribute('aria-expanded')].join(); })()`);
        if (told !== [words.more, words.more, "false"].join()) throw new Error(`${what}: pane ${n + 1}'s "…" does not have its name and tooltip: ${told}`);
        // Every control is in the bar or in the menu, and in one of them only.
        await byKeyboard(n);
        const names = await driver.evaluate(`[...${ITEMS}.map((e) => e.textContent.trim()), ...[...${bar(n)}.querySelectorAll('button')].filter((e) => e !== ${more(n)}).map((e) => e.getAttribute('aria-label'))].sort().join(' | ')`);
        const wanted = [words.up, words.newFolder, words.hidden, words.follow, words.local, words.hide].sort();
        const same = await driver.evaluate(`${JSON.stringify(wanted)}.sort().join(' | ')`);
        if (names !== same) throw new Error(`${what}: pane ${n + 1}'s bar and menu have ${names}, not ${same}`);
        await driver.pressKey(await page.mark("the menu's focused item", "document.activeElement"), "Escape");
        await onMore(n, "after Escape");
        // On from the keyboard, off with the pointer.
        await byKeyboard(n);
        await ticked(words.hidden, false);
        await chooseByKeyboard(words.hidden);
        await onMore(n, "after an item chosen with Enter");
        await byPointer(n);
        await ticked(words.hidden, true);
        await ticked(words.local, false);
        if (n === 0) await page.shot(`05hf-files-bar-menu-${language}`);
        await click(words.hidden);
        await onMore(n, "after an item clicked");
      }
      await byPointer(0);
      await click(words.local);
      await page.waitFor("this computer's files in pane 1", `(${paneFiles(0)}?.querySelector('.files-local .files-path')?.value ?? '') !== ''`);
      await page.waitFor(`the focus still in pane 1's bar`, `${bar(0)}.contains(document.activeElement)`);
      await filesBarsRight(page, `${what}, with this computer's files`);
      await tabThroughFilesBar(page, bar(0, true), `${what}, this computer's side`);
      await tabThroughFilesBar(page, bar(0), `${what}, the server's side with this computer's files`);
      await page.shot(`05hg-files-bar-split-two-lists-${language}`);
      await byPointer(0, true);
      await ticked(words.hidden, false);
      await driver.pressKey(await page.mark("the menu's focused item", "document.activeElement"), "Escape");
      await page.waitFor(`the focus on "…" of this computer's side`, `!${MENU} && document.activeElement === ${more(0, true)}`);
      await byPointer(0);
      await click(words.local);
      await page.waitFor("this computer's files hidden", `!${paneFiles(0)}.querySelector('.files-local')`);
    }
    await saveSettings({ language: "en" });
    await page.waitFor("the panel in English", `${more(0)}?.title === 'More'`);
    log("two panes' files bars hold every control at 900 × 600, in the bar or in its menu, by keyboard and by pointer, and Tab slides neither pane");

    // The focus goes with its control: to "…" when it goes to the menu, and back with it.
    const HIDDEN = `${bar(1)}?.querySelector('.files-hidden')`;
    await sized(wide);
    await page.waitFor("pane 2's hidden files' tick box", `!!${HIDDEN}?.querySelector('input') && !${more(1)}`);
    await driver.evaluate(`(${HIDDEN}.querySelector('input').focus(), true)`);
    await sized(least);
    await onMore(1, "when the control that had it went to the menu");
    await filesBarsRight(page, "narrow again");
    await sized(wide);
    await page.waitFor("the focus back on the tick box", `document.activeElement === ${HIDDEN}?.querySelector('input')`);
    // The window made wide with the menu open: the menu and its button go, the focus stays in the bar.
    await sized(least);
    await onMore(1, "again");
    await byKeyboard(1);
    await sized(wide);
    await page.waitFor("the menu closed with its button, and the focus in the bar", `!${MENU} && !${more(1)} && ${bar(1)}.contains(document.activeElement)`);
    await sized(least);

    await byKeyboard(1);
    await chooseByKeyboard("Hide files");
    await page.waitFor("pane 2's files hidden, and the focus in its terminal", `!${paneFiles(1)} && document.activeElement === ${PANES}[1].querySelector('.xterm-helper-textarea')`);
    await byPointer(0);
    await click("Hide files");
    await page.waitFor("pane 1's files hidden, and the focus in its terminal", `!${paneFiles(0)} && document.activeElement === ${PANES}[0].querySelector('.xterm-helper-textarea')`);
    log("a control's focus passes to its menu's button and back, and Hide files from the menu leaves it in the terminal");
  } finally {
    await saveSettings({ language: "en" });
    if (!(await driver.viewport(null)) && before) await driver.resizeWindow(before.width, before.height);
  }
  await page.waitFor("the window's own size again", `innerWidth !== 900`);
  await focusTerminal(1);
  await page.waitFor("the focus in pane 2", `${PANES}[1].dataset.focused === 'true'`);
  await closedAndTyped(page, 0);
  await page.waitFor("one terminal again", terminalsThere(1));
  if (sideHidden) {
    await connections();
    await page.waitFor("the side panel hidden again", `!${SIDE}`);
  }
}

/** SSH-389: in a tab split into panes, the tab's menu and the commands act on the pane with the
 *  focus. Each of two panes has its files shown and hidden while the other's stay as they are, from
 *  the menu, from the palette and with the command's keys, and the menu's entry says which it will
 *  do there. The menu's "Connection log" opens the focused pane's, and "Close other tabs" leaves the
 *  tab both of its panes. */
async function menuActsOnTheFocusedPane(page) {
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane')]`;
  const TABS = `[...document.querySelectorAll('[role=tab]')]`;
  const MENU = `document.querySelector('.menu')`;
  const FILES_ENTRY = `[...(${MENU}?.querySelectorAll('[role=menuitem]') ?? [])].map((e) => e.textContent.trim()).find((text) => text === 'Show files' || text === 'Hide files')`;
  const TWO_CONNECTED = `${PANES}.length === 2 && ${PANES}.every((p) => p.querySelector('.session-status')?.innerText.includes('Connected'))`;
  /** Both panes at once: the wrong one changed is seen, and not only the right one left alone. */
  const shown = (what, selector, left, right) =>
    page.waitFor(what, `${PANES}.map((p) => !!p.querySelector('${selector}')).join() === '${left},${right}'`);
  const files = (left, right, how) => shown(`the files shown ${how}: left ${left}, right ${right}`, ".files", left, right);
  /** Alt and an arrow: the pane on that side takes the focus. */
  const focus = async (side) => {
    await pressAlt(side === "left" ? "ArrowLeft" : "ArrowRight", false);
    await page.waitFor(`the focus in the ${side} pane`, `${PANES}[${side === "left" ? 0 : 1}].dataset.focused === 'true'`);
  };
  const fromMenu = async (entry) => {
    await page.openMenu("the split tab", `${TABS}[0]`);
    const said = await page.waitFor("the menu's entry for the files", FILES_ENTRY);
    if (said !== entry) throw new Error(`the tab's menu says "${said}", not "${entry}"`);
    await page.act(`the menu's "${entry}"`, `[...${MENU}.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === '${entry}')`, "(e) => e.click()");
  };
  const toggle = {
    "from the tab's menu": (on) => fromMenu(on ? "Show files" : "Hide files"),
    "from the palette": () => fromPalette(page, "Show or hide the server's files"),
    "with its keys": () => pressCtrlShift("X"),
  };

  await pressAlt("+", true);
  await page.waitFor("two panes, both connected", TWO_CONNECTED);
  // The command has no keys of its own.
  await saveSettings({ shortcuts: { toggle_files: "Ctrl+Shift+X" } });
  try {
    await page.waitFor("the command's keys in the palette's settings", `window.__TAURI_INTERNALS__.invoke('get_settings').then((s) => s.settings.shortcuts.toggle_files === 'Ctrl+Shift+X')`);
    for (const [how, press] of Object.entries(toggle)) {
      // The new pane, on the right, has the focus first: it is not the one the strip lists.
      await focus("right");
      await press(true);
      await files(false, true, how);
      await focus("left");
      await press(true);
      await files(true, true, how);
      await focus("right");
      await press(false);
      await files(true, false, how);
      if (how === "from the tab's menu") await page.shot("05hh-files-of-one-pane");
      await press(true);
      await files(true, true, `again ${how}`);
      await press(false);
      await files(true, false, `again ${how}`);
      await focus("left");
      await press(false);
      await files(false, false, how);
      log(`each pane's files shown and hidden on their own ${how}`);
    }
  } finally {
    await saveSettings({ shortcuts: {} });
  }

  await focus("right");
  await tabMenu(page, "Smoke password", "Connection log");
  await shown("the connection log of the right pane alone", ".log-panel", false, true);
  await tabMenu(page, "Smoke password", "Connection log");
  await shown("no connection log", ".log-panel", false, false);
  log("the menu's Connection log is the focused pane's");

  // A copy of the tab, and the split one's menu while the copy is in front.
  await tabMenu(page, "Smoke password", "Duplicate");
  await page.waitFor("the copy in front, connected", `${TABS}.length === 2 && ${TABS}[1].getAttribute('aria-selected') === 'true' && ${PANES}.length === 1 && ${PANES}[0].querySelector('.session-status')?.innerText.includes('Connected')`);
  const SESSIONS = `window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.length)`;
  const open = await driver.evaluate(SESSIONS);
  await tabMenu(page, "Smoke password", "Close other tabs");
  await page.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
  await page.act("the confirmation's action", `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`, "(e) => e.click()");
  await page.waitFor("the copy closed", `${TABS}.length === 1`);
  await page.waitFor("its session gone", `${SESSIONS}.then((n) => n < ${open})`);
  await page.waitFor("the split tab with both of its panes connected", TWO_CONNECTED);
  const left = await driver.evaluate(SESSIONS);
  if (left !== open - 1) throw new Error(`closing the other tab closed ${open - left} sessions, not 1`);
  log("Close other tabs closed the other tab alone, and the split tab kept both of its panes");

  await focus("right");
  await closedAndTyped(page, 0);
  await page.waitFor("one terminal again", `${PANES}.length === 1`);
}

/** Files from the system's file manager over and onto a terminal (SSH-150), as Tauri's own drop
 *  events, which the window cannot tell from a real drag: at the middle of `terminal`, in
 *  physical pixels. Returns what the terminal showed while they were over it, and drops them
 *  only with `drop`. */
async function dragOntoTerminal(paths, { drop = true, terminal = `document.querySelector('.tab-panel:not([hidden]) .terminal-host')` } = {}) {
  return driver.evaluate(`(async () => {
    const r = (${terminal}).getBoundingClientRect();
    const s = window.devicePixelRatio;
    const position = { x: (r.left + r.width / 2) * s, y: (r.top + r.height / 2) * s };
    const emit = (event, payload) => window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event, payload });
    const paths = ${JSON.stringify(paths)};
    await emit('tauri://drag-enter', { paths, position });
    await emit('tauri://drag-over', { position });
    let over = '';
    for (let i = 0; i < 50 && over === ''; i++) {
      await new Promise((done) => setTimeout(done, 50));
      over = document.querySelector('.terminal-drop')?.textContent ?? '';
    }
    if (${drop}) await emit('tauri://drag-drop', { paths, position });
    else await emit('tauri://drag-leave', null);
    return over;
  })()`);
}

/** What a drop on the terminal said, at the foot of its tab. */
function dropNotice() {
  return `document.querySelector('.tab-panel:not([hidden]) .terminal-drop-notice')`;
}

async function dismissDropNotice(page) {
  const close = await page.mark("the drop's notice's close", `${dropNotice()}?.querySelector('.icon-button')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(close)}).click()`);
  await page.waitFor("the drop's notice gone", `!${dropNotice()}`);
}

/** Checks the route of the transfer whose row says `text`: from `from` to `to`, and the same in
 *  the tooltip, where a route cut short is read whole (SSH-365). */
async function routeReadsWhole(page, text, from, to) {
  const route = await page.waitFor(
    `the route of ${text}`,
    `(() => { const e = [...document.querySelectorAll('#transfers-panel .transfer-route')].find((r) => r.textContent.includes(${JSON.stringify(text)})); return e && { says: e.textContent, tooltip: e.title }; })()`,
  );
  if (!route.says.startsWith(from) || !route.says.endsWith(to)) throw new Error(`the route of ${text} is not from ${from} to ${to}: ${route.says}`);
  if (route.tooltip !== route.says) throw new Error(`the route of ${text} says ${JSON.stringify(route.says)}, and its tooltip ${JSON.stringify(route.tooltip)}`);
}

/** Waits until the uploads into the folder `remote` are all done, and returns how many there
 *  were: only those, as an earlier step may leave its own jobs in the queue. Then clears the
 *  finished ones. */
async function transfersDone(page, remote) {
  const ours = `jobs.filter((job) => job.direction === 'upload' && job.remote.startsWith(${JSON.stringify(`${remote}/`)}))`;
  const count = await page.waitFor(
    `the uploads into ${remote} done in the queue`,
    `window.__TAURI_INTERNALS__.invoke('transfers_list').then((jobs) => ${ours}).then((ours) => ours.length > 0 && ours.every((job) => job.state.kind === 'done') && ours.length)`,
  );
  await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('transfers_clear_finished')`);
  return count;
}

/** SSH-150 (FILE-10), before the shell reports its directory: a file dropped on the terminal
 *  asks where it goes, from the home folder (the explorer is hidden), with the snippet that
 *  would make the shell say it; the folder typed gets it, through the queue. */
async function dropAsksWhere(page) {
  const local = mkdtempSync(join(dirs.top, "drop-"));
  writeFileSync(join(local, "asked.txt"), "asked-here\n");
  const remote = `/tmp/spelaion-drop-asked-${process.pid}`;
  await page.typeInTerminal(`mkdir -p ${remote} && echo drop-made-$((6*7))`);
  await page.waitForTerminal("drop-made-42");
  const over = await dragOntoTerminal([join(local, "asked.txt")]);
  if (!over.includes("you will be asked where")) throw new Error(`over the terminal it said: ${JSON.stringify(over)}`);
  const field = await page.mark("the folder asked for", `document.querySelector('dialog[open] input.input-code')`);
  const start = await driver.evaluate(`document.querySelector(${JSON.stringify(field)}).value`);
  if (!start.startsWith("/")) throw new Error(`the question started from ${JSON.stringify(start)}, not the home folder`);
  if (!(await driver.evaluate(`(document.querySelector('dialog[open] .files-snippet-code')?.textContent ?? '').startsWith('__spelaion_cwd')`))) {
    throw new Error("the question did not offer the snippet");
  }
  await page.shot("05b-drop-asks-where");
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(field)});
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(`${remote}/`)});
    e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  const upload = await page.mark("the question's Upload", `[...document.querySelectorAll('dialog[open] button[type=submit]')].find((b) => b.textContent.trim() === 'Upload')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(upload)}).click()`);
  await page.waitFor("the upload queued", `(${dropNotice()}?.textContent ?? '').includes(${JSON.stringify(`Queued to upload to ${remote} (1).`)})`);
  await transfersDone(page, remote);
  await page.typeInTerminal(`cat ${remote}/asked.txt && rm -rf ${remote}`);
  await page.waitForTerminal("asked-here");
  await dismissDropNotice(page);
  rmSync(local, { recursive: true, force: true });
  log(`a file dropped on a shell that reports nothing asked where (from ${start}) and went to ${remote}`);
}

/** SSH-150 (FILE-10), once the shell reports its directory: three files and a folder dropped
 *  on the terminal after a `cd` arrive in that directory through the queue, the directory shown
 *  while they are over it; and not one byte reaches the shell: a `cat` reading the terminal
 *  meanwhile gets nothing. "Show transfers" opens the queue. */
async function dropWhereTheShellIs(page) {
  const local = mkdtempSync(join(dirs.top, "drop-"));
  for (const name of ["a.txt", "b.txt", "c.txt"]) writeFileSync(join(local, name), `${name}\n`);
  mkdirSync(join(local, "sub dir"));
  writeFileSync(join(local, "sub dir", "inner.txt"), "inner\n");
  const paths = ["a.txt", "b.txt", "c.txt", "sub dir"].map((name) => join(local, name));
  const remote = `/tmp/spelaion-drop-${process.pid}`;
  const input = `/tmp/spelaion-drop-input-${process.pid}`;
  await page.typeInTerminal(`mkdir -p ${remote} && cd ${remote}`);
  const deadline = Date.now() + 30_000;
  let over = "";
  while (!over.includes(remote)) {
    if (Date.now() > deadline) throw new Error(`over the terminal it said: ${JSON.stringify(over)}`);
    over = await dragOntoTerminal(paths, { drop: false });
  }
  if (over !== `Drop to upload to ${remote}`) throw new Error(`over the terminal it said: ${JSON.stringify(over)}`);
  // Whatever reached the shell's input now would be in this file, byte by byte (`-icanon`: a
  // line with no Enter counts too, SSH-291).
  await page.typeInTerminal(
    `stty -icanon min 1 time 0; echo reading-$((40 + 9)); timeout 12 cat > ${input}; stty icanon; ` +
      `echo "input-bytes:$(wc -c < ${input} | tr -d ' ')"`,
  );
  await page.waitForTerminal("reading-49");
  // Not anchored at the row's start: the terminal echoes what the cat reads, and a shell that
  // does not say the cat was ended (ash says "Terminated") prints the count on that same row.
  const inputBytes = `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].map((r) => /input-bytes:(\\d+)$/.exec(r.textContent.trim())?.[1]).find((n) => n !== undefined)`;
  await dragOntoTerminal(paths);
  await page.waitFor("the uploads queued", `(${dropNotice()}?.textContent ?? '').includes(${JSON.stringify(`Queued to upload to ${remote} (4).`)})`);
  const early = await driver.evaluate(`${inputBytes} ?? null`);
  if (early !== null) throw new Error(`the cat reading the terminal ended (${early} bytes) before the files were dropped: it saw only part of the drop`);
  await page.shot("05c-dropped-on-terminal");
  const show = await page.mark("the notice's Show transfers", `[...(${dropNotice()}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Show transfers')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(show)}).click()`);
  await page.waitFor("the transfers panel", `!!document.getElementById('transfers-panel')`);
  await routeReadsWhole(page, "a.txt", join(local, "a.txt"), `${remote}/a.txt`);
  const count = await transfersDone(page, remote);
  if (count !== 4) throw new Error(`the queue had ${count} transfers, not 4`);
  await driver.evaluate(`document.querySelector('button[aria-controls="transfers-panel"]').click()`);
  await page.waitFor("the transfers panel hidden", `!document.getElementById('transfers-panel')`);
  const got = await page.waitFor("what reached the shell's input while the files were dropped", inputBytes);
  if (got !== "0") throw new Error(`something was typed into the terminal while files were dropped on it: its shell's input got ${got} bytes`);
  await page.typeInTerminal(`echo "listing:$(ls -A | sort | tr '\\n' ',')inner:$(cat 'sub dir/inner.txt')"`);
  await page.waitForTerminal("listing:a.txt,b.txt,c.txt,sub dir,inner:inner");
  await page.typeInTerminal(`cd / && rm -rf ${remote} ${input}`);
  await dismissDropNotice(page);
  rmSync(local, { recursive: true, force: true });
  log(`three files and a folder dropped on the terminal went to ${remote} through the queue, and the shell's input got nothing`);
}

/** The rectangles of the tab in front and of its terminals, `[panel, ...terminals]`. */
function boxes() {
  return driver.evaluate(`(() => {
    const panel = document.querySelector('.tab-panel:not([hidden])');
    const box = (e) => { const r = e.getBoundingClientRect(); return { w: r.width, h: r.height }; };
    return [box(panel), ...[...panel.querySelectorAll('.terminal-host')].map(box)];
  })()`);
}

/** SSH-410: whatever its height, the terminal of the tab in front has its last row whole, and no room
 *  for one more. Its tab is made shorter a pixel at a time, a row's height in all. */
async function rowsWhole() {
  const { row, tried, wrong } = await driver.evaluate(`(async () => {
    const panel = document.querySelector('.tab-panel:not([hidden])');
    const host = panel.querySelector('.terminal-host');
    const frame = () => new Promise((done) => requestAnimationFrame(done));
    const look = () => {
      const screen = host.querySelector('.xterm-screen').getBoundingClientRect();
      const row = screen.height / host.querySelectorAll('.xterm-rows > div').length;
      const spare = host.getBoundingClientRect().bottom - screen.bottom;
      return { row, spare, right: spare >= -1 && spare < row + 1 };
    };
    const { row } = look();
    let tried = 0;
    try {
      for (let less = 0; less <= Math.ceil(row); less++) {
        panel.style.paddingBottom = less + 'px';
        await frame();
        // The rows are fitted once the page knows the terminal's new size: at most 2 s for it.
        for (const until = performance.now() + 2000; !look().right && performance.now() < until; ) await frame();
        await frame();
        tried++;
        if (!look().right) return { row, tried, wrong: { less, height: host.getBoundingClientRect().height, ...look() } };
      }
      return { row, tried, wrong: null };
    } finally {
      panel.style.paddingBottom = '';
    }
  })()`);
  if (wrong) throw new Error(`the terminal's last row is cut, or one more would fit: ${JSON.stringify(wrong)}`);
  log(`the terminal's last row is whole at ${tried} heights, one pixel apart (a row is ${row} px)`);
}

/** SSH-173 (SSH-40): a single terminal fills its whole tab; a split tab shows both panes,
 *  each filling its half, with a divider between them. */
async function panesFill(page) {
  const [panel, terminal] = await boxes();
  // The status line under it and the padding take a little; the rest is the terminal's.
  if (!(terminal && terminal.h >= panel.h * 0.85 && terminal.w >= panel.w * 0.95)) {
    throw new Error(`the terminal does not fill its tab: ${JSON.stringify({ panel, terminal })}`);
  }
  await rowsWhole();
  await markViews();
  // Alt+Shift+Plus splits to the right, Alt+Shift+Minus down: each time a second session of
  // the same server, in a pane of its own; then Ctrl+Shift+W closes it, asking first.
  for (const [key, row] of [["+", true], ["-", false]]) {
    await pressAlt(key, true);
    await page.waitFor("two panes and a divider", `document.querySelectorAll('.tab-panel:not([hidden]) .pane').length === 2 && !!document.querySelector('.tab-panel:not([hidden]) .pane-divider')`);
    await page.waitFor("the second pane's terminal", terminalsThere(2));
    const [split, one, other] = await boxes();
    for (const half of [one, other]) {
      const along = row ? half.w / split.w : half.h / split.h;
      const across = row ? half.h / split.h : half.w / split.w;
      if (!(half && along >= 0.4 && along <= 0.6 && across >= 0.8)) {
        throw new Error(`a pane does not fill its half: ${JSON.stringify({ row, split, one, other })}`);
      }
    }
    await page.shot(row ? "05g-split-right" : "05h-split-down");
    await viewsKept([1, null], "the first split");
    await closedAndTyped(page, 0);
    await page.waitFor("one terminal again", `${terminalsThere(1)} && !document.querySelector('.tab-panel:not([hidden]) .pane-divider')`);
    await viewsKept([1], "the last split closed");
    const [again, alone] = await boxes();
    if (!(alone && alone.h >= again.h * 0.85)) throw new Error(`the terminal does not fill its tab again: ${JSON.stringify({ again, alone })}`);
  }
  log(`a terminal fills its tab (${Math.round(terminal.h)} of ${Math.round(panel.h)} px high), and each pane its half`);

  // A split inside a split: the second pane split down, closed, then closed itself.
  await pressAlt("+", true);
  await page.waitFor("the second pane's terminal", terminalsThere(2));
  await markViews();
  await pressAlt("-", true);
  await page.waitFor("the third pane's terminal, inside the second's split", terminalsThere(3));
  await viewsKept([1, 2, null], "a split inside a split");
  await page.shot("05ha-split-nested");
  await closedAndTyped(page, 1);
  await page.waitFor("two terminals again", terminalsThere(2));
  await viewsKept([1, 2], "the inner split closed");
  await pressAlt("ArrowRight", false);
  await page.waitFor("the focus in the second pane", `!!document.activeElement?.closest('.pane[data-focused]') && document.querySelectorAll('.tab-panel:not([hidden]) .pane')[1]?.dataset.focused === 'true'`);
  await closedAndTyped(page, 0);
  await page.waitFor("one terminal again", terminalsThere(1));
  await viewsKept([1], "both splits closed");
  log("splits opened and closed, one inside the other, and no pane that stayed was attached again");
}

/** A pane's key: Alt, with Shift or not, and `key`. */
function pressAlt(key, shift) {
  return driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, altKey: true, shiftKey: ${shift}, bubbles: true }))`,
  );
}

/** An expression: the tab in front has `count` terminals, each with what xterm.js puts in it. A
 *  `.terminal-host` is in the page a moment before that, so counting the hosts is not enough for
 *  a step that then uses what is inside one. */
function terminalsThere(count) {
  return `((hosts) => hosts.length === ${count} && hosts.every((e) => e.querySelector('.xterm')))([...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')])`;
}

/** Numbers the terminals of the tab in front, from 1 in their order, for `viewsKept`. The number
 *  is on what xterm.js puts in the page, which lives as long as the view: it goes when the view
 *  detaches, and a view attached anew has none. Wait for `terminalsThere` first: one left with no
 *  number would pass for one attached again, so it fails here. */
async function markViews() {
  const missing = await driver.evaluate(`(() => {
    const views = [...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')].map((e) => e.querySelector('.xterm'));
    views.forEach((e, at) => { if (e) e.dataset.smokeView = String(at + 1); });
    return views.flatMap((e, at) => (e ? [] : [at + 1]));
  })()`);
  if (missing.length > 0) throw new Error(`the terminals cannot be numbered: xterm.js has put nothing yet in number ${missing.join(", ")} of the tab in front`);
}

/** The terminals of the tab in front are those `markViews` numbered so, in this order (`null`:
 *  one opened since): none of them was detached and attached again (SSH-290). */
async function viewsKept(expected, when) {
  const views = await driver.evaluate(
    `[...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')].map((e) => { const n = e.querySelector('.xterm')?.dataset.smokeView; return n ? Number(n) : null; })`,
  );
  if (JSON.stringify(views) !== JSON.stringify(expected)) {
    throw new Error(`after ${when}, the terminals' views are ${JSON.stringify(views)}, not ${JSON.stringify(expected)}: one was attached again`);
  }
}

/** Closes the focused pane with Ctrl+Shift+W, answering its question, and types a line in the
 *  tab's terminal number `left` (from 0) the moment it has closed: it reaches the shell, sent
 *  once (SSH-290). `n` is new each time, so an earlier answer cannot pass for this one. */
async function closedAndTyped(page, left) {
  readyProbes += 1;
  const input = await page.mark("the input of the pane left", `document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')[${left}]?.querySelector('.xterm-helper-textarea')`);
  await pressCtrlShift("W");
  await page.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
  const confirm = await page.mark("the confirmation's action", `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(confirm)}).click()`);
  await driver.typeInto(input, SHELL.ready(readyProbes));
  await driver.pressEnter(input);
  const answer = `ready-${readyProbes}-42`;
  await page.waitFor(
    `"${answer}" in the pane left`,
    `[...(document.querySelector(${JSON.stringify(input)})?.closest('.terminal-host')?.querySelectorAll('.xterm-rows > div') ?? [])].some((r) => r.textContent.trim() === ${JSON.stringify(answer)})`,
  );
  log(`a line typed as the pane beside closed reached its shell ("${answer}")`);
}

/** Runs the palette's command whose name starts with `name` (SSH-47). */
async function fromPalette(page, name) {
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  const item = await page.mark(
    `the palette's ${name}`,
    `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith(${JSON.stringify(name)}))`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).click()`);
  await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);
}

/** A command the system's own shell answers with `local-42`, which its line does not hold:
 *  PowerShell on Windows, a POSIX shell (bash, zsh, sh) elsewhere. (A function: the scenario
 *  runs before the module's later constants are set.) */
function localCommand() {
  return windows
    ? { command: "Write-Output ('lo' + 'cal-' + (6*7))", expect: "local-42" }
    : { command: `echo "lo""cal-$((6*7))"`, expect: "local-42" };
}

/** Types `LOCAL.command` into the terminal `host` (an expression for its `.terminal-host`) until
 *  its output shows there: a shell that has just started may lose what arrives before its
 *  prompt (ConPTY does), and nothing is sent again once it answered. */
async function localAnswers(page, host) {
  const LOCAL = localCommand();
  const input = await page.mark("the local shell's input", `${host}?.querySelector('.xterm-helper-textarea')`);
  const answered = `[...(${host}?.querySelectorAll('.xterm-rows > div') ?? [])].some((r) => r.textContent.trim() === ${JSON.stringify(LOCAL.expect)})`;
  for (let attempt = 1; attempt <= 10; attempt++) {
    await driver.typeInto(input, LOCAL.command);
    await driver.pressEnter(input);
    try {
      await page.waitFor(`"${LOCAL.expect}" in the local shell`, answered, 3_000);
      log(`the local shell answered "${LOCAL.command}" (attempt ${attempt})`);
      return;
    } catch {
      // Not yet: the shell may still be starting.
    }
  }
  throw new Error(`the local shell never answered "${LOCAL.command}"`);
}

/** SSH-264: the line under each pane names its connection on the left, and says its state with
 *  its padlock on the right. With a local shell beside "Smoke password", each pane's line has its
 *  own name; made short, the name is cut with an ellipsis (the whole name in its title) while
 *  the state and the padlock keep their room. */
async function paneNames(page) {
  const LINES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .session-status')]`;
  await fromPalette(page, "Local shell beside the pane");
  await page.waitFor(
    "two panes, each with its status line",
    `document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host').length === 2 && ${LINES}.length === 2 && ${LINES}.every((l) => l.querySelector('.session-state')?.innerText.includes('Connected'))`,
  );
  const lines = await driver.evaluate(`${LINES}.map((line) => {
    const name = line.querySelector('.session-name');
    const state = line.querySelector('.session-state');
    const box = (e) => e.getBoundingClientRect();
    return {
      name: name?.textContent,
      title: name?.title,
      state: state?.querySelector(':scope > span')?.textContent,
      padlock: !!state?.querySelector('.session-exchange'),
      nameLeft: box(name).left - box(line).left,
      stateRight: box(line).right - box(state).right,
      nameBeforeState: box(name).right <= box(state).left,
    };
  })`);
  const [remote, local] = lines;
  const shell = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true] .tab-name')?.textContent.trim()`);
  if (!(remote?.name === "Smoke password" && remote.title === "Smoke password" && remote.state === "Connected" && remote.padlock)) {
    throw new Error(`the remote pane's line says ${JSON.stringify(remote)}`);
  }
  // The local shell's pane has the focus, so the tab is named by its shell, as its line.
  if (!(local?.name && local.name !== remote.name && local.name === shell && local.state === "Connected")) {
    throw new Error(`the local shell's line says ${JSON.stringify(local)} (its tab: ${shell})`);
  }
  for (const line of lines) {
    // The name at the line's start, the state at its end, nothing overlapping.
    if (!(line.nameBeforeState && line.nameLeft < 40 && line.stateRight < 40)) {
      throw new Error(`a line is not name left, state right: ${JSON.stringify(line)}`);
    }
  }
  // Renaming the tab offers the name it has now, that pane's (SSH-389).
  await tabMenu(page, shell, "Rename…");
  const hint = await page.waitFor("the tab's name asked", `document.querySelector('dialog[open] input')?.placeholder`);
  if (hint !== shell) throw new Error(`the split tab "${shell}" is renamed from "${hint}"`);
  await page.clickButton("Cancel");
  await page.waitFor("the rename put away", `!document.querySelector('dialog[open]')`);
  await page.shot("05ia-pane-names");
  // Made short, the name is cut and the state and the padlock are whole.
  const cut = await driver.evaluate(`(() => {
    const line = ${LINES}[0];
    const name = line.querySelector('.session-name');
    const state = line.querySelector('.session-state');
    const room = state.getBoundingClientRect().width;
    const style = getComputedStyle(line);
    // Its padding and gap, the state's room and half the name: the line can show no more.
    const around = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + parseFloat(style.columnGap || '0');
    line.style.boxSizing = 'border-box';
    line.style.width = (around + room + name.scrollWidth / 2) + 'px';
    const result = {
      nameCut: name.scrollWidth > name.clientWidth,
      nameShown: name.clientWidth > 0,
      ellipsis: getComputedStyle(name).textOverflow,
      stateWhole: state.scrollWidth <= state.clientWidth + 1 && Math.abs(state.getBoundingClientRect().width - room) < 1,
      stateInside: state.getBoundingClientRect().right <= line.getBoundingClientRect().right + 1,
    };
    return result;
  })()`);
  await page.shot("05ib-pane-name-cut");
  await driver.evaluate(`(${LINES}[0].style.width = '', ${LINES}[0].style.boxSizing = '', true)`);
  if (!(cut.nameCut && cut.nameShown && cut.ellipsis === "ellipsis" && cut.stateWhole && cut.stateInside)) {
    throw new Error(`made short, the line did not cut the name only: ${JSON.stringify(cut)}`);
  }
  await pressCtrlShift("W");
  await page.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
  const confirm = await page.mark("the confirmation's action", `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(confirm)}).click()`);
  await page.waitFor("the remote pane alone again", `document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host').length === 1`);
  log(`each pane's line names its connection ("${remote.name}", "${local.name}"), and a short one cuts the name, not the state`);
}

/** ADR-041 (TERM-13): "Smoke password"'s CPU, memory and disk, turned on in its menu, come to its
 *  status line before the state and outside what is announced; turned off there, they go. The
 *  server counts its sessions as before: nothing asks. */
async function serverFigures(page) {
  const LINE = `document.querySelector('.tab-panel:not([hidden]) .session-status')`;
  const chooseOfServer = async (text) => {
    const row = await page.mark(
      'the tree row "Smoke password"',
      `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.querySelector('.connection-name')?.textContent === 'Smoke password')`,
    );
    await driver.evaluate(
      `(() => { const e = document.querySelector(${JSON.stringify(row)}); const b = e.getBoundingClientRect();
                e.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 10, clientY: b.top + 5 })); })()`,
    );
    await chooseInMenu(page, text);
  };
  // They are turned on from the tree: the side panel is shown if an earlier step hid it.
  const hidden = await driver.evaluate(`!document.querySelector('#connections-panel')`);
  if (hidden) {
    await fromPalette(page, "Hide or show the side panel");
    await page.waitFor("the side panel", `!!document.querySelector('#connections-panel .connection-tree')`);
  }
  if (await driver.evaluate(`!!${LINE}.querySelector('.session-figures')`)) throw new Error("the figures show before anyone turned them on");
  await chooseOfServer("Show CPU, memory and disk");
  // The CPU is the difference between two readings, a second apart.
  const shown = await page.waitFor(
    SHELL.figures.what,
    `(() => { const t = ${LINE}.querySelector('.session-figures')?.textContent ?? ''; return ${SHELL.figures.text}.test(t) && t; })()`,
  );
  const place = await driver.evaluate(`(() => {
    const figures = ${LINE}.querySelector('.session-figures');
    const state = ${LINE}.querySelector('.session-state');
    return {
      beforeState: figures.getBoundingClientRect().right <= state.getBoundingClientRect().left,
      announced: !!figures.closest('[role=status]'),
      title: figures.title,
      asked: !!document.querySelector('dialog[open]'),
    };
  })()`);
  if (!(place.beforeState && !place.announced && place.title.includes(SHELL.figures.title) && !place.asked)) {
    throw new Error(`the figures are not where they go: ${JSON.stringify(place)}`);
  }
  await page.shot("05ic-server-figures");
  await chooseOfServer("Hide CPU, memory and disk");
  await page.waitFor("the figures gone", `!${LINE}.querySelector('.session-figures')`);
  if (hidden) {
    await fromPalette(page, "Hide or show the side panel");
    await page.waitFor("the side panel hidden again", `!document.querySelector('#connections-panel')`);
  }
  log(`the server's status line says "${shown}" once turned on in its menu, and nothing of it once turned off`);
}

/** SSH-108 (WORK-8): a shell of this computer, the system's own, opens in a pane beside the
 *  remote session in the same tab and answers a command; then in a tab of its own. Each asks
 *  before it closes, as a live session does. */
async function localShell(page) {
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')]`;
  await fromPalette(page, "Local shell beside the pane");
  await page.waitFor("the local shell's pane beside the remote one", `${PANES}.length === 2 && !!document.querySelector('.tab-panel:not([hidden]) .pane-divider')`);
  // The new pane is the second, to the right, and has the focus.
  await localAnswers(page, `${PANES}.at(-1)`);
  await page.shot("05i-local-shell-beside");
  await pressCtrlShift("W");
  await page.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
  const confirm = await page.mark("the confirmation's action", `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(confirm)}).click()`);
  await page.waitFor("the remote pane alone again", `${PANES}.length === 1`);

  const before = await driver.evaluate(`document.querySelectorAll('[role=tab]').length`);
  await fromPalette(page, "New local shell");
  await page.waitFor("a tab of its own", `document.querySelectorAll('[role=tab]').length === ${before + 1}`);
  await localAnswers(page, `${PANES}.at(-1)`);
  await page.shot("05j-local-shell-tab");
  // Named by its program (pwsh, bash, zsh…), which the system chose.
  const name = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true] .tab-name').textContent.trim()`);
  log(`the local shell's tab is "${name}"`);
  // A local shell has no files: a drop on it says so, and nothing is queued (SSH-150).
  const jobs = `window.__TAURI_INTERNALS__.invoke('transfers_list').then((jobs) => jobs.length)`;
  const queued = await driver.evaluate(jobs);
  const over = await dragOntoTerminal([join(here, "run.mjs")]);
  if (!over.includes("This session has no files")) throw new Error(`over the local shell it said: ${JSON.stringify(over)}`);
  await page.waitFor("the drop said no files", `(${dropNotice()}?.textContent ?? '').startsWith('Nothing was uploaded')`);
  if ((await driver.evaluate(jobs)) !== queued) {
    throw new Error("a drop on a local shell queued a transfer");
  }
  await dismissDropNotice(page);
  await page.closeTab(name, { asks: true });
}

/** SSH-263: a clean exit closes its pane, and the tab with its last pane (on by default). A copy
 *  of "Smoke password" is split in two; `exit` in one pane closes that pane while the other stays
 *  connected and still answers; `exit` in the last pane closes the copy's tab. */
async function cleanExitClosesPane(page) {
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')]`;
  const STATUSES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .session-status')].map((s) => s.innerText)`;
  const TABS = `document.querySelectorAll('[role=tab]').length`;
  /** Types `line` and Enter in pane `host`, an expression. */
  const typeIn = async (host, line) => {
    const input = await page.mark("the pane's input", `${host}?.querySelector('.xterm-helper-textarea')`);
    await driver.typeInto(input, line);
    await driver.pressEnter(input);
    log(`typed "${line}" in a pane`);
  };
  const tabs = await driver.evaluate(TABS);
  await tabMenu(page, "Smoke password", "Duplicate");
  await page.waitFor("the copy in a tab of its own", `${TABS} === ${tabs + 1}`);
  await page.waitForStatus("Connected");
  // Alt+Shift+Plus: a second session of the server, in a pane to the right, with the focus.
  await driver.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '+', altKey: true, shiftKey: true, bubbles: true }))`);
  await page.waitFor("two panes, both connected", `${terminalsThere(2)} && ${STATUSES}.length === 2 && ${STATUSES}.every((t) => t.includes('Connected'))`);
  const SESSIONS = `window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.length)`;
  const open = await driver.evaluate(SESSIONS);

  // The tab's first pane exits, the one that names it: the tab passes to the other (SSH-290).
  await markViews();
  await typeIn(`${PANES}[0]`, "exit");
  await page.waitFor("that pane closed, the other alone in the tab", `${PANES}.length === 1 && !document.querySelector('.tab-panel:not([hidden]) .pane-divider')`);
  if ((await driver.evaluate(TABS)) !== tabs + 1) throw new Error("a clean exit in one pane of two closed the tab");
  await viewsKept([2], "the tab's first pane closed");
  await page.waitFor("its session gone", `${SESSIONS}.then((n) => n === ${open - 1})`);
  const left = await driver.evaluate(STATUSES);
  if (!(left.length === 1 && left[0].includes("Connected"))) throw new Error(`the pane left says ${JSON.stringify(left)}`);
  // The pane left still takes input: its shell answers.
  await typeIn(`${PANES}[0]`, config.command);
  await page.waitFor(
    `"${config.expect}" in the pane left`,
    `[...(${PANES}[0]?.querySelectorAll('.xterm-rows > div') ?? [])].some((r) => r.textContent.trim() === ${JSON.stringify(config.expect)})`,
  );
  await page.shot("05jb-clean-exit-pane");

  await typeIn(`${PANES}[0]`, "exit");
  await page.waitFor("the copy's tab closed with its last pane", `${TABS} === ${tabs}`);
  await page.waitForStatus("Connected");
  log("a clean exit closed its pane, the other stayed and answered; the last pane's closed its tab");
}

/** SSH-43 (WORK-4, ADR-009): an input group across two windows. A second session of the server
 *  moves to a new window; the first window's tab starts a group, the new window's joins it; both
 *  members, each in its window, show the marker with the group's size, in its pane and its tab;
 *  a line typed once in the new window is answered by both shells; and one action leaves. */
async function inputGroupAcrossWindows(page) {
  const MARKER = `document.querySelector('.tab-panel:not([hidden]) .pane-header .group-mark')`;
  const TAB_MARKER = `document.querySelector('[role=tab][aria-selected=true] .group-mark')`;
  /** Waits until `expression` holds in the window `label`, which is not the one driven. */
  const waitIn = async (label, what, expression) => {
    for (const deadline = Date.now() + 20_000; Date.now() < deadline; ) {
      if (await driver.evaluateIn(label, expression)) return;
      await new Promise((done) => setTimeout(done, 200));
    }
    throw new Error(`timed out waiting for ${what} in the window "${label}"`);
  };
  await tabMenu(page, "Smoke password", "Duplicate");
  await page.waitFor(
    "the copy's session connected",
    `window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.length === 2 && s.every((x) => x.state.state === 'connected'))`,
  );
  // The core lists the copy's session before the page's tab holds it (the tab learns it from
  // `open_session`'s reply, which comes after the core has recorded the server as recent), and
  // a tab that has no session yet stays where it is. The pane in front says
  // "Connected" only once its tab holds its session.
  await page.waitFor(
    "the copy's tab holding its session",
    `document.querySelectorAll('[role=tab]').length === 2 && document.querySelector('[role=tab][aria-selected=true]') === document.querySelectorAll('[role=tab]')[1] && (document.querySelector('.tab-panel:not([hidden]) .session-status')?.innerText ?? '').includes('Connected')`,
  );
  // The copy, in front, to a new window: opened first, to watch its view from the start.
  const other = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('open_window', { tabs: [] })`);
  await page.waitFor("the new window", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 1)`);
  await watchViews(other);
  await moveToOtherWindow(page, other);
  await driver.switchTo("main");
  await page.waitFor("one tab left in the first window", `document.querySelectorAll('[role=tab]').length === 1`);

  await tabMenu(page, "Smoke password", "New input group with this tab");
  await page.waitFor("the first member's marker", `${MARKER}?.textContent.includes(' · sessions: 1')`);

  await driver.switchTo(other);
  const tab = await page.mark("the copy's tab", `document.querySelector('[role=tab]')`);
  await driver.evaluate(`(() => { const b = document.querySelector(${JSON.stringify(tab)}).getBoundingClientRect();
    document.querySelector(${JSON.stringify(tab)}).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 5, clientY: b.top + 5 })); })()`);
  const join = await page.mark("the menu's Add to input group", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.startsWith('Add to input group'))`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(join)}).click()`);
  // The marker on each member, in each window: its pane says the group's size, its tab the group.
  const both = `!!(${MARKER}?.textContent.includes('sessions: 2') && ${TAB_MARKER}?.textContent.startsWith('Group '))`;
  await page.waitFor("the marker on the new window's member", both);
  await waitIn("main", "the marker on the first window's member", both);
  await tabNamesInSight();
  await page.shot("05k-input-group");

  // Typed once here, answered by both shells: the core wrote it to every member.
  await waitUntilHeard(page);
  await page.typeInTerminal(SHELL.groupLine);
  await page.waitForTerminal("group-43");
  await waitIn("main", "the line's answer in the other member", `${rows()}.some((r) => r.trim() === 'group-43')`);
  log("a line typed in one window was answered by the input group's member in the other");

  // One action leaves: the copy leaves, and the first member is alone in its group.
  const leave = await driver.evaluate(`${MARKER}.nextElementSibling.getAttribute('aria-label')`);
  await page.clickButton(leave, { label: true });
  await page.waitFor("no marker on the copy", `!${MARKER} && !${TAB_MARKER}`);
  await waitIn("main", "the first member alone in its group", `!!${MARKER}?.textContent.includes(' · sessions: 1')`);

  // The copy closes, and its window with it; then the first member leaves too.
  await page.closeTab("Smoke password", { asks: true });
  await page.waitFor("no tab left in the new window", `document.querySelectorAll('[role=tab]').length === 0`);
  await driver.evaluate(`(window.__TAURI_INTERNALS__.invoke('close_window'), true)`);
  await driver.switchTo("main");
  await page.waitFor("the new window closed", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 0)`);
  await page.clickButton(leave, { label: true });
  await page.waitFor("no marker on the first member", `!${MARKER}`);
}

/** SSH-44 (WORK-5): the command bar sends a line to exactly the sessions ticked. Two panes of
 *  the same server; only the second is ticked; its output shows the line's, and the first
 *  pane's never does. */
async function commandBar(page) {
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')]`;
  const rowsOf = (n) => `[...(${PANES}[${n}]?.querySelectorAll('.xterm-rows > div') ?? [])].map((r) => r.textContent.trim())`;
  await driver.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '+', altKey: true, shiftKey: true, bubbles: true }))`);
  await page.waitFor(
    "a second pane of the same server, both connected",
    `${PANES}.length === 2 && (() => { const s = [...document.querySelectorAll('.tab-panel:not([hidden]) .session-status')]; return s.length === 2 && s.every((e) => e.innerText.includes('Connected')); })()`,
  );
  await fromPalette(page, "Show or hide the command bar");
  await page.waitFor("the command bar", `!!document.querySelector('.command-bar')`);
  // The newest session of the server is the second pane's: the bar lists them in the order
  // they opened, numbered when they share a name.
  const TARGET = `[...document.querySelectorAll('.command-bar-target')].filter((t) => t.textContent.startsWith('Smoke password')).at(-1)`;
  const second = await page.mark("the second pane's session in the bar", `${TARGET}?.querySelector('input')`);
  const chosen = await driver.evaluate(`${TARGET}.querySelector('label').firstChild.textContent`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(second)}).click()`);
  const line = await page.mark("the command bar's line", `document.querySelector('.command-bar-line')`);
  await driver.typeInto(line, SHELL.bar);
  await driver.pressEnter(line);
  await page.waitFor("the bar saying where the line went", `document.querySelector('.command-bar-status')?.textContent === ${JSON.stringify(`Sent to ${chosen}.`)}`);
  await page.waitFor(`"bar-42" in the second pane`, `${rowsOf(1)}.includes('bar-42')`);
  await page.shot("05kc-command-bar");
  const first = await driver.evaluate(rowsOf(0));
  if (first.includes("bar-42")) throw new Error(`the line reached a session that was not ticked: ${JSON.stringify(first)}`);
  log("the command bar's line reached the ticked session, and only it");
  // Escape in its line closes the bar; the second pane closes, asking first.
  await driver.evaluate(`document.querySelector(${JSON.stringify(line)}).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  await page.waitFor("the command bar closed", `!document.querySelector('.command-bar')`);
  await closedAndTyped(page, 0);
  await page.waitFor("one pane again", `${PANES}.length === 1`);
}

/** SSH-356: fourteen pinned servers scroll in their part of the side panel, and the tree under them
 *  keeps its rows; End and Home bring the selected server into sight. The servers are written and
 *  pinned for the step, and removed after it. */
async function manyPinned(page) {
  const folder = join(dirs.personal, "servers", "many-pinned");
  mkdirSync(folder, { recursive: true });
  const ids = Array.from({ length: 14 }, (_, n) => `many-pinned/pin-${String(n + 1).padStart(2, "0")}`);
  const invoke = (command) =>
    driver.evaluate(
      `Promise.all(${JSON.stringify(ids)}.map((id) => window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, { key: { folder: null, id } }))).then(() => true)`,
    );
  const LIST = `document.querySelector('.at-hand')`;
  try {
    for (const id of ids) {
      writeFileSync(join(dirs.personal, "servers", `${id}.toml`), `schema_version = 1\nname = "P${id.slice(-6)}"\nhost = "smoke-pinned.invalid"\n`);
    }
    await page.waitFor("the step's folder in the tree", `!!(${folderRow("many-pinned")})`);
    await invoke("pin_connection");
    await page.waitFor("the fourteen pinned", `${LIST}?.querySelectorAll('[role=group]')[0]?.querySelectorAll('[role=option]').length >= 14`);
    await page.shot("02c-many-pinned");
    const room = await driver.evaluate(
      `(() => { const list = ${LIST}; const row = document.querySelector('.connection-tree .tree-row').getBoundingClientRect().height;
        return { panel: list.closest('.sidebar').clientHeight, list: list.clientHeight, all: list.scrollHeight, rows: document.querySelector('.connection-tree').clientHeight / row }; })()`,
    );
    if (room.list > room.panel / 2 + 1 || room.all <= room.list || room.rows < 4) {
      throw new Error(`the pinned servers do not scroll in half the panel, leaving the tree four rows: ${JSON.stringify(room)}`);
    }
    const list = await page.mark("the pinned servers", LIST);
    for (const [key, at] of [
      ["End", -1],
      ["Home", 0],
    ]) {
      await driver.pressKey(list, key);
      await page.waitFor(
        `${key}'s server selected and in sight`,
        `(() => { const l = ${LIST}.getBoundingClientRect(); const e = [...${LIST}.querySelectorAll('[role=option]')].at(${at}); const b = e.getBoundingClientRect();
          return e.getAttribute('aria-selected') === 'true' && b.top >= l.top - 1 && b.bottom <= l.bottom + 1; })()`,
        5_000,
      );
    }
    log(`fourteen pinned servers scroll in ${room.list} of the side panel's ${room.panel} pixels, and the tree keeps ${Math.floor(room.rows)} rows`);
  } finally {
    await invoke("unpin_connection").catch(() => {});
    rmSync(folder, { recursive: true, force: true });
  }
  await page.waitFor("the step's folder gone from the tree", `!(${folderRow("many-pinned")})`);
}

/** SSH-406, SSH-408: that the notice `banner` (an expression) is drawn, and announced, as what it is:
 *  `info` in the colors and with the icon of information, as a status; `failure` in those of an
 *  error, as an alert. */
async function drawnAs(page, what, banner, tone) {
  const wanted = tone === "info" ? { role: "status", icon: "info", token: "info" } : { role: "alert", icon: "circle-alert", token: "danger" };
  const now = `((e) => { if (!e) return null;
    const token = (name) => { const p = document.createElement('span'); p.style.color = getComputedStyle(document.documentElement).getPropertyValue(name); document.body.append(p);
      const color = getComputedStyle(p).color; p.remove(); return color; };
    const s = getComputedStyle(e);
    return { role: e.getAttribute('role'), icon: e.querySelector('svg')?.getAttribute('class') ?? '', text: e.innerText,
      colored: s.color === token('--${wanted.token}-fg') && s.backgroundColor === token('--${wanted.token}-soft') }; })(${banner})`;
  const seen = await page.waitFor(what, now);
  if (seen.role !== wanted.role || !seen.colored || !seen.icon.split(" ").includes(`lucide-${wanted.icon}`)) {
    throw new Error(`${what} is not drawn as ${tone === "info" ? "information" : "what failed"}: ${JSON.stringify(seen)}`);
  }
  log(`${what}: ${tone}, role=${seen.role}`);
}

/** The side panel's notice that says `text`. */
function treeNotice(text) {
  return `[...document.querySelectorAll('aside.sidebar .sidebar-banner')].find((e) => e.innerText.includes(${JSON.stringify(text)}))`;
}

/** "Start forwards" in the menu of the server `name` of the tree. */
async function startForwards(page, name) {
  await page.openMenu(`the server "${name}"`, `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith(${JSON.stringify(name)}))`);
  await page.act("Start forwards", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === 'Start forwards')`, "(e) => e.click()");
}

/** SSH-408: that a server's forwards are starting, or that it has none, is information, not what
 *  failed. The one that starts goes to a port where nothing answers: only its start is of interest. */
async function forwardsNotices(page) {
  const files = ["none", "one"].map((name) => join(dirs.personal, "servers", `smoke-forwards-${name}.toml`));
  const server = (name) => `schema_version = 1\nname = "${name}"\nhost = "127.0.0.1"\nport = 9\nuser = "nobody"\nauth = ["password"]\n`;
  writeFileSync(files[0], server("Smoke forwards none"));
  writeFileSync(files[1], `${server("Smoke forwards one")}\n[[forwards]]\ntype = "dynamic"\nport = 0\n`);
  await startForwards(page, "Smoke forwards none");
  await drawnAs(page, "the notice that a server has no forwards", treeNotice("Smoke forwards none has no forwards"), "info");
  await startForwards(page, "Smoke forwards one");
  await drawnAs(page, "the notice that a forward is starting", treeNotice("1 forward of Smoke forwards one is starting"), "info");
  await page.shot("60-forward-starting");
  for (const file of files) rmSync(file);
  await page.waitFor("the servers gone from the tree", `![...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke forwards'))`);
}

/** SSH-73 (WORK-9): a snippet written in Settings' Snippets, pinned as a button, goes to the
 *  session in front with its button; from the palette, its dialog shows the line the session
 *  will get (its `$$` made a `$`) before Send. Then its keys send it, but not with a dialog open
 *  ([`shortcutsBehindADialog`]). */
async function snippets(page) {
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host')]`;
  const ANSWERS = `[...(${PANES}[0]?.querySelectorAll('.xterm-rows > div') ?? [])].filter((r) => r.textContent.trim() === 'snip-43').length`;
  const setValue = async (label, value) => {
    const field = await page.field(label);
    await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(field)});
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(value)});
      e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  };
  await page.clickButton("Settings", { label: true });
  await page.clickButton("Snippets");
  await page.waitForDialog("Saved lines");
  await drawnAs(page, "the note of Settings' Snippets", "document.querySelector('dialog[open] .settings-banner')", "info");
  await page.clickButton("Add a snippet");
  await setValue("Name", "Smoke snip");
  await setValue("Line", SHELL.snip);
  await setValue("Keys", "Ctrl+Alt+U");
  const pin = await page.mark(
    "the snippet's button box",
    `[...document.querySelectorAll('dialog[open] .field-check')].find((e) => e.textContent.includes('A button above the terminal'))?.querySelector('input')`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(pin)}).click()`);
  await page.clickButton("Save snippet");
  await page.waitFor("the snippet listed", `[...document.querySelectorAll('dialog[open] .host-row')].some((e) => e.textContent.startsWith('Smoke snip'))`);
  const file = join(dirs.personal, "ssh", "snippets", "Smoke snip.toml");
  if (!existsSync(file) || !readFileSync(file, "utf8").includes("button = true")) {
    throw new Error("Settings' Snippets did not write ssh/snippets/Smoke snip.toml");
  }
  await page.shot("05l-snippets-settings");
  await page.clickButton("Close settings", { label: true });
  await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);

  // Its button sends it to the session in front.
  const before = await driver.evaluate(ANSWERS);
  const button = await page.mark("the snippet's button", `[...document.querySelectorAll('.snippet-bar .snippet-button')].find((e) => e.textContent === 'Smoke snip')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(button)}).click()`);
  await page.waitFor(`"snip-43" in the terminal`, `${ANSWERS} === ${before + 1}`);
  await page.shot("05m-snippet-button");
  log("the snippet's button sent it to the session in front");

  // SSH-366: the bar scrolls sideways, so what is drawn outside it is cut: the whole focus ring is
  // inside, and a button half out of the bar comes into it with the focus.
  const rings = await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(button)}); const bar = e.closest('.snippet-bar');
    const look = () => { e.blur(); e.focus({ focusVisible: true });
      const s = getComputedStyle(e); const out = parseFloat(s.outlineOffset) + parseFloat(s.outlineWidth); const b = e.getBoundingClientRect(); const r = bar.getBoundingClientRect();
      return { drawn: s.outlineStyle === 'solid' && parseFloat(s.outlineWidth) > 0, scrolled: bar.scrollLeft,
        whole: b.left - out >= r.left - 0.5 && b.top - out >= r.top - 0.5 && b.right + out <= r.right + 0.5 && b.bottom + out <= r.bottom + 0.5 }; };
    const first = look(); e.style.marginInlineStart = bar.clientWidth - e.offsetWidth / 2 + 'px'; const half = look();
    e.style.marginInlineStart = ''; bar.scrollLeft = 0; return { first, half }; })()`);
  if (![rings.first, rings.half].every((ring) => ring.drawn && ring.whole) || !(rings.half.scrolled > 0)) {
    throw new Error(`the snippet button's focus ring is not seen whole in its bar: ${JSON.stringify(rings)}`);
  }

  // From the palette: its dialog, the line the session will get, then Send.
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  await driver.typeInto(await page.mark("the palette's field", `document.querySelector('dialog[open] .palette-search')`), "smoke snip");
  const entry = await page.mark(
    "the palette's snippet",
    `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith('Send snippet: Smoke snip'))`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(entry)}).click()`);
  await page.waitFor(
    "the snippet's dialog, with the line the session gets",
    `[...document.querySelectorAll('dialog[open] .snippet-preview-line')].map((e) => e.textContent).join('|') === ${JSON.stringify(SHELL.snipSent)}`,
  );
  await page.shot("05n-snippet-dialog");
  const send = await page.mark("the dialog's Send", `[...document.querySelectorAll('dialog[open] .button-primary')].find((e) => e.textContent === 'Send')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(send)}).click()`);
  await page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  await page.waitFor(`"snip-43" again`, `${ANSWERS} === ${before + 2}`);
  log("the palette's snippet showed its line, then sent it");

  await shortcutsBehindADialog(page, () => driver.evaluate(ANSWERS));
}

/** SSH-379: while a dialog is open no shortcut acts on what is behind it. Over a connected
 *  session, with a name typed in the connection editor, a snippet's keys (Ctrl+Alt+U) do not send its
 *  line, and neither the keys of the tabs, of the panes nor of the app's views do anything: the
 *  dialog stays with what was typed. With it closed, the snippet's keys send the line. */
async function shortcutsBehindADialog(page, answers) {
  const press = (key, { ctrl = false, shift = false, alt = false } = {}) =>
    driver.evaluate(
      `((document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, ctrlKey: ${ctrl}, shiftKey: ${shift}, altKey: ${alt}, bubbles: true, cancelable: true })), true)`,
    );
  // The side panel has New connection: shown with its keys if a step before left it hidden, and
  // hidden again at the end.
  const SIDE = `!!document.querySelector('aside.sidebar')`;
  const hidden = !(await driver.evaluate(SIDE));
  if (hidden) await press("b", { ctrl: true });
  await page.waitFor("the side panel", SIDE);
  await page.clickButton("New connection…", { label: true });
  await page.waitFor("the connection dialog", `!!document.querySelector('dialog[open]')`);
  await page.fill("Name", "typed over a session");
  const name = await page.field("Name");
  const look = () =>
    driver.evaluate(`(async () => ({
      dialogs: [...document.querySelectorAll('dialog[open] .dialog-title')].map((e) => e.textContent),
      typed: document.querySelector(${JSON.stringify(name)})?.value ?? null,
      tabs: [...document.querySelectorAll('.tab-strip [role=tab]')].map((e) => e.textContent + e.getAttribute('aria-selected')),
      panes: document.querySelectorAll('.tab-panel:not([hidden]) .pane').length,
      beside: document.querySelectorAll('.tab-panel:not([hidden]) .containers-panel').length,
      side: !!document.querySelector('aside.sidebar'),
      windows: (await window.__TAURI_INTERNALS__.invoke('other_windows')).length,
    }))()`);
  const before = await answers();
  const asItWas = JSON.stringify(await look());
  for (const [what, key, modifiers] of [
    ["the snippet's Ctrl+Alt+U", "u", { ctrl: true, alt: true }],
    ["Ctrl+W", "w", { ctrl: true }],
    ["Ctrl+Shift+W", "W", { ctrl: true, shift: true }],
    ["Alt+Shift+Plus", "+", { alt: true, shift: true }],
    ["Ctrl+Shift+K", "K", { ctrl: true, shift: true }],
    ["Ctrl+Shift+P", "P", { ctrl: true, shift: true }],
    ["Ctrl+,", ",", { ctrl: true }],
    ["Ctrl+B", "b", { ctrl: true }],
    ["Ctrl+Shift+Y", "Y", { ctrl: true, shift: true }],
    ["Ctrl+Shift+N", "N", { ctrl: true, shift: true }],
  ]) {
    await press(key, modifiers);
    // Nothing is to happen, so there is nothing to wait for but time.
    await new Promise((done) => setTimeout(done, 400));
    const now = await look();
    if (JSON.stringify(now) !== asItWas) throw new Error(`${what} acted behind the open dialog: ${asItWas} became ${JSON.stringify(now)}`);
    if ((await answers()) !== before) throw new Error(`${what} sent the snippet to the session behind the open dialog`);
  }
  await page.clickButton("Cancel");
  await page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  // Sent once now, after anything sent before it.
  await press("u", { ctrl: true, alt: true });
  for (let waited = 0; (await answers()) !== before + 1; waited += 100) {
    if (waited > 10_000) throw new Error(`the snippet's keys, with no dialog, left ${(await answers()) - before} answers more, not 1`);
    await new Promise((done) => setTimeout(done, 100));
  }
  if (hidden) await press("b", { ctrl: true });
  await page.waitFor("the side panel as it was", hidden ? `!(${SIDE})` : SIDE);
  log("with a dialog open no shortcut acted behind it, a snippet's keys included; with it closed they sent the snippet");
}

/** SSH-138 (WORK-10): a folder of twelve servers of the same host and one that cannot be
 *  reached opens as a grid in one input group, after the question that lists them (thirteen is
 *  above the default ten). The production one asks before it joins; a line typed reaches the
 *  twelve; the unreachable one shows its failure in its pane. Then the grid spreads into tabs
 *  and gathers back, with every session kept. The folder is written for the step and removed
 *  after it, so the rest of the test sees the tree it expects. */
async function openSeveral(page) {
  const cluster = join(dirs.personal, "servers", "cluster");
  mkdirSync(cluster, { recursive: true });
  const server = (name, host, port, extra = "") =>
    `schema_version = 1\nname = "${name}"\nhost = "${host}"\nport = ${port}\nuser = "${config.user}"\n` +
    `auth = ["key", "password"]\nidentity_file = '${config.key}'\n${extra}`;
  for (let n = 1; n <= 12; n += 1) {
    const name = `Cluster ${String(n).padStart(2, "0")}`;
    writeFileSync(join(cluster, `node-${String(n).padStart(2, "0")}.toml`), server(name, config.host, config.port, n === 12 ? 'env = "prod"\n' : ""));
  }
  // Nothing listens on port 9 here: connecting is refused.
  writeFileSync(join(cluster, "zz-unreachable.toml"), server("Cluster unreachable", "127.0.0.1", 9));
  const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane')]`;
  try {
    const folder = await page.mark(
      'the tree row "cluster"',
      `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.trim().startsWith('cluster'))`,
    );
    await driver.evaluate(
      `(() => { const e = document.querySelector(${JSON.stringify(folder)}); const b = e.getBoundingClientRect();
                e.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 10, clientY: b.top + 5 })); })()`,
    );
    await page.clickButton("Open all as a grid, typing into all (13)");
    const asked = await page.waitForDialog("Open 13 servers?");
    if (!asked.includes("Cluster unreachable") || !asked.includes("Cluster 01")) throw new Error(`the question does not list the servers: ${asked}`);
    await page.shot("07c-open-several-question");
    await page.clickButton("Open 13");
    await page.waitFor("thirteen panes in one tab", `document.querySelectorAll('[role=tab]').length === 1 && ${PANES}.length === 13`);

    // Each pane connects on its own; a question a server asks is answered as it comes, one at a
    // time (the key is unlocked already where the server takes it). Then the production one
    // asks before it joins the group.
    const READY = `window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) =>
      s.filter((x) => x.state.state === 'connected').length === 12 && s.length === 13)`;
    for (const deadline = Date.now() + 120_000; ; ) {
      if (Date.now() > deadline) throw new Error("the twelve did not connect");
      const open = await driver.evaluate(`document.querySelector('dialog[open]')?.innerText ?? ''`);
      if (open.startsWith("Join the input group?")) break;
      const secret = open.startsWith("Password")
        ? [config.password, "Log in"]
        : open.startsWith("Unlock private key")
          ? [config.passphrase, "Unlock key"]
          : null;
      if (secret) {
        await page.answerSecret(...secret);
        // Each question names its server: the next one is another text, or none.
        await page.waitFor("the answered question gone", `(document.querySelector('dialog[open]')?.innerText ?? '') !== ${JSON.stringify(open)}`);
      } else {
        await new Promise((done) => setTimeout(done, 300));
      }
    }
    const question = await driver.evaluate(`document.querySelector('dialog[open]').innerText`);
    if (!question.includes("Cluster 12")) throw new Error(`the production server's question does not name it: ${question}`);
    await page.shot("07d-open-several-guarded");
    const join = await page.mark("the question's join button", `document.querySelector('dialog[open] .button-danger')`);
    await driver.evaluate(`document.querySelector(${JSON.stringify(join)}).click()`);
    await page.waitFor("twelve connected panes", READY, 60_000);
    await page.waitFor(
      "the marker on each of the twelve",
      `${PANES}.filter((p) => /^Input group \\d+ · sessions: 12$/.test(p.querySelector('.group-mark')?.textContent ?? '')).length === 12`,
    );
    // The unreachable one is the pane with no marker: in no group, its failure in its status.
    const failed = await page.waitFor(
      "the unreachable server's failure in its pane",
      `${PANES}.find((p) => !p.querySelector('.group-mark') && /Could not reach hop 1/.test(p.innerText))?.innerText`,
    );
    log(`the unreachable server's pane says: ${failed.replace(/\s+/g, " ")}`);

    // Typed once, answered in all twelve.
    await page.typeInTerminal(SHELL.groupLine);
    const ANSWERED = `${PANES}.filter((p) => [...p.querySelectorAll('.xterm-rows > div')].some((r) => r.textContent.trim() === 'group-43')).length`;
    await page.waitFor("the line answered in all twelve", `${ANSWERED} === 12`);
    await page.shot("07e-open-several-grid");
    log("a line typed once was answered by the twelve servers of the grid");

    // The grid into tabs and back, with every session kept.
    const SESSIONS = `window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.map((x) => x.session).sort((a, b) => a - b).join())`;
    const before = await driver.evaluate(SESSIONS);
    await fromPalette(page, "Spread the grid into tabs");
    await page.waitFor("thirteen tabs", `document.querySelectorAll('[role=tab]').length === 13`);
    await frontTabInSight(page);
    await fromPalette(page, "Gather all tabs into a grid");
    await page.waitFor("one tab of thirteen panes again", `document.querySelectorAll('[role=tab]').length === 1 && ${PANES}.length === 13`);
    await page.waitFor("each terminal rebuilt with the line's answer", `${ANSWERED} === 12`);
    const after = await driver.evaluate(SESSIONS);
    if (after !== before) throw new Error(`the sessions changed: ${before} became ${after}`);
    log("the grid spread into tabs and gathered back with its twelve sessions");

    await fromPalette(page, "Leave the input group");
    await page.waitFor("no marker left", `!document.querySelector('.tab-panel:not([hidden]) .group-mark')`);
    const name = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true]').textContent.trim()`);
    await page.closeTab(name.match(/Cluster \S+/)?.[0] ?? name, { asks: true });
    await page.waitFor("no tab left", `document.querySelectorAll('[role=tab]').length === 0`);
  } finally {
    rmSync(cluster, { recursive: true, force: true });
  }
  await page.waitFor("the cluster folder gone from the tree", `![...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.trim().startsWith('cluster'))`);
}

/** SSH-378: with more tabs than fit, the tab that comes to the front is in sight in the strip,
 *  chosen with the keys, opened, or left in front by the one that closed. It stays in sight as it
 *  grows, as the strip narrows and as its keys move it (SSH-384); and a strip that was scrolled by
 *  hand stays where it is while no other tab comes to the front. */
async function frontTabInSight(page) {
  const STRIP = `document.querySelector('.tab-strip[role=tablist]')`;
  const look = () =>
    driver.evaluate(`(() => {
      const strip = ${STRIP}; const s = strip.getBoundingClientRect(); const tab = strip.querySelector('.tab[data-active=true]'); const b = tab.getBoundingClientRect();
      const all = [...strip.querySelectorAll('.tab')];
      return { at: all.indexOf(tab), of: all.length, name: tab.querySelector('.tab-name').textContent, seen: b.left >= s.left && b.right <= s.right, scrolled: strip.scrollLeft, room: strip.scrollWidth - strip.clientWidth };
    })()`);
  const scroll = (to) => driver.evaluate(`(${STRIP}.scrollLeft = ${to}, ${STRIP}.scrollLeft)`);
  const inFront = async (how, at) => {
    await page.waitFor(`the tab ${at} in front, ${how}`, `[...${STRIP}.querySelectorAll('.tab')].findIndex((e) => e.dataset.active === 'true') === ${at}`);
    // The strip gives a tab chosen with its keys the focus in the next frame, and WebKitGTK
    // scrolls to it after that.
    await driver.evaluate(`new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => done(true)))))`);
    const now = await look();
    const stray = await driver.evaluate(`document.activeElement?.closest('.tab:not([data-active=true])')?.textContent ?? null`);
    if (stray !== null) throw new Error(`${how}, the focus is on a tab that is not in front: ${stray}`);
    if (!now.seen) throw new Error(`the tab in front, ${how}, is out of sight in the strip: ${JSON.stringify(now)}`);
  };
  const press = (key, more = "") =>
    driver.evaluate(`(document.querySelector('[role=tab][aria-selected=true]').dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true${more} })), true)`);

  const start = await look();
  if (start.room <= 0) throw new Error(`${start.of} tabs fit in the strip, so this shows nothing`);
  await press("PageDown", ", ctrlKey: true");
  await inFront("after Ctrl+PageDown", (start.at + 1) % start.of);
  await press("End");
  await inFront("after End", start.of - 1);
  await press("PageDown", ", ctrlKey: true");
  await inFront("after Ctrl+PageDown on the last one", 0);
  await press("PageUp", ", ctrlKey: true");
  await inFront("after Ctrl+PageUp on the first one", start.of - 1);
  // The second key before the frame that gives the End tab the focus, as when the app is busy.
  await driver.evaluate(`(async () => {
    const press = (key, ctrlKey) => document.querySelector('[role=tab][aria-selected=true]').dispatchEvent(new KeyboardEvent('keydown', { key, ctrlKey, bubbles: true, cancelable: true }));
    press('End', false); await Promise.resolve(); press('PageDown', true); return true;
  })()`);
  await inFront("after End and Ctrl+PageDown in one frame", 0);
  // Back to the last one, the focus in its terminal: one on a tab would bring that tab into sight.
  await press("PageUp", ", ctrlKey: true");
  await inFront("after Ctrl+PageUp again", start.of - 1);

  // The one in front grows, as when its state is written in it: in sight, it stays in sight.
  const grow = async (by) => {
    await driver.evaluate(`(${STRIP}.querySelector('.tab[data-active=true] .tab-label').style.paddingRight = ${JSON.stringify(by)}, true)`);
    await new Promise((done) => setTimeout(done, 300));
  };
  await grow("60px");
  await inFront("after it grew", start.of - 1);
  // The strip narrows and widens, as with the window: by a little, and to less than the tab, which
  // then does not fit and is whole again when there is room.
  const narrow = async (by) => {
    await driver.evaluate(`(${STRIP}.style.marginRight = ${JSON.stringify(by)}, true)`);
    await new Promise((done) => setTimeout(done, 300));
  };
  await narrow("300px");
  await inFront("after the strip narrowed", start.of - 1);
  await driver.evaluate(`(${STRIP}.style.maxWidth = '90px', true)`);
  await new Promise((done) => setTimeout(done, 300));
  await driver.evaluate(`(${STRIP}.style.maxWidth = '', true)`);
  await new Promise((done) => setTimeout(done, 300));
  await inFront("after the strip was narrower than it", start.of - 1);
  await narrow("");
  await inFront("after the strip widened", start.of - 1);
  // Scrolled away by hand, the strip stays there though that tab grows, the strip narrows and is
  // drawn again.
  await scroll(0);
  await grow("90px");
  await narrow("300px");
  await narrow("");
  await driver.evaluate(`(${STRIP}.querySelector('.tab').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 300, clientY: 60 })), true)`);
  await page.waitFor("the tab's menu", `!!document.querySelector('[role=menu]')`);
  await driver.evaluate(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
  await page.waitFor("the menu closed", `!document.querySelector('[role=menu]')`);
  await grow("");
  const left = await look();
  if (left.scrolled !== 0) throw new Error(`the strip scrolled by hand moved with no other tab in front: ${JSON.stringify(left)}`);

  // Moved by its keys, all along the strip and back.
  await press("End");
  await inFront("after End, before it is moved", start.of - 1);
  for (let at = start.of - 2; at >= 0; at -= 1) {
    await press("ArrowLeft", ", shiftKey: true");
    await inFront("moved left with its keys", at);
  }
  for (let at = 1; at < start.of; at += 1) {
    await press("ArrowRight", ", shiftKey: true");
    await inFront("moved right with its keys", at);
  }

  // Opened, and closed with the strip scrolled away from it. It answers nothing, so it asks nothing.
  const folder = await page.mark('the tree row "cluster"', `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.trim().startsWith('cluster'))`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(folder)}).dispatchEvent(new MouseEvent('click', { bubbles: true })), true)`);
  await page.open("Cluster unreachable");
  await page.waitFor("one tab more", `${STRIP}.querySelectorAll('.tab').length === ${start.of + 1}`);
  const opened = await look();
  if (!opened.seen || opened.name !== "Cluster unreachable") throw new Error(`the tab opened is out of sight in the strip: ${JSON.stringify(opened)}`);
  await page.waitFor("its failure", `/Could not reach hop 1/.test(document.querySelector('.tab-panel:not([hidden])')?.innerText ?? '')`);
  await page.waitFor("the failure in its tab", `!!${STRIP}.querySelector('.tab[data-active=true] .tab-state-trouble')`);
  await inFront("after it failed", start.of);
  await page.shot("07e-tab-in-sight");
  await scroll(0);
  await driver.evaluate(`(${STRIP}.querySelector('.tab[data-active=true] .tab-close').click(), true)`);
  await page.waitFor("that tab closed", `${STRIP}.querySelectorAll('.tab').length === ${start.of}`);
  const next = await look();
  if (!next.seen) throw new Error(`the tab left in front by the one closed is out of sight in the strip: ${JSON.stringify(next)}`);
  // The one that was in front before the step, for what follows it.
  await driver.evaluate(`(${STRIP}.querySelectorAll('[role=tab]')[${start.at}].click(), true)`);
  await inFront("after a click", start.at);
  log(`with ${start.of} tabs, ${start.room} px more than fit, the one in front was in sight however it got there`);
}

/** SSH-230: servers chosen one by one in the tree, with Ctrl+click, open together as a grid from
 *  their menu; the one left out of a folder of four stays out, and a plain click chooses one
 *  again. */
async function chooseSeveral(page) {
  const picked = join(dirs.personal, "servers", "picked");
  mkdirSync(picked, { recursive: true });
  for (let n = 1; n <= 4; n += 1) {
    writeFileSync(
      join(picked, `node-${n}.toml`),
      `schema_version = 1\nname = "Picked ${n}"\nhost = "${config.host}"\nport = ${config.port}\nuser = "${config.user}"\n` +
        `auth = ["key", "password"]\nidentity_file = '${config.key}'\n`,
    );
  }
  const ROW = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.trim().startsWith(${JSON.stringify(name)}))`;
  const click = async (name, modifiers = {}) => {
    const row = await page.mark(`the tree row "${name}"`, ROW(name));
    await driver.evaluate(
      `(document.querySelector(${JSON.stringify(row)}).dispatchEvent(new MouseEvent('click', { bubbles: true, ...${JSON.stringify(modifiers)} })), true)`,
    );
  };
  const SELECTED = `[...document.querySelectorAll('[role=tree] [role=treeitem][aria-selected=true]')].map((e) => e.querySelector('.connection-name')?.textContent ?? '')`;
  try {
    const TABS = `document.querySelectorAll('[role=tab]').length`;
    const tabsBefore = await driver.evaluate(TABS);
    await click("picked");
    await page.waitFor("the folder's servers", `!!(${ROW("Picked 4")})`);
    await click("Picked 1");
    await click("Picked 2", { ctrlKey: true });
    await click("Picked 4", { ctrlKey: true });
    const chosen = await page.waitFor("three servers chosen", `(() => { const s = ${SELECTED}; return s.length === 3 && s; })()`);
    if (chosen.join() !== "Picked 1,Picked 2,Picked 4") throw new Error(`the servers chosen are not the three clicked: ${chosen.join()}`);
    await page.shot("07f-chosen");
    await page.accessible("the servers chosen");
    const on = await page.mark('the tree row "Picked 2"', ROW("Picked 2"));
    await driver.evaluate(
      `(() => { const e = document.querySelector(${JSON.stringify(on)}); const b = e.getBoundingClientRect();
                e.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 10, clientY: b.top + 5 })); return true; })()`,
    );
    await page.clickButton("Open all as a grid (3)");
    const PANES = `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane')]`;
    await page.waitFor("three panes in one new tab", `${TABS} === ${tabsBefore + 1} && ${PANES}.length === 3`);
    // Each asks what it needs, one question at a time, as when a folder opens.
    const CONNECTED = `window.__TAURI_INTERNALS__.invoke('list_sessions').then((all) => { const s = all.filter((x) => x.name.startsWith('Picked'));
      return s.length === 3 && s.every((x) => x.state.state === 'connected') && s.map((x) => x.name).sort().join(); })`;
    let names = false;
    for (const deadline = Date.now() + 60_000; !names; ) {
      if (Date.now() > deadline) throw new Error("the three did not connect");
      const open = await driver.evaluate(`document.querySelector('dialog[open]')?.innerText ?? ''`);
      const secret = open.startsWith("Password") ? [config.password, "Log in"] : open.startsWith("Unlock private key") ? [config.passphrase, "Unlock key"] : null;
      if (secret) {
        await page.answerSecret(...secret);
        await page.waitFor("the answered question gone", `(document.querySelector('dialog[open]')?.innerText ?? '') !== ${JSON.stringify(open)}`);
      } else {
        names = await driver.evaluate(CONNECTED);
        if (!names) await new Promise((done) => setTimeout(done, 300));
      }
    }
    if (names !== "Picked 1,Picked 2,Picked 4") throw new Error(`the grid's sessions are not the three chosen: ${names}`);
    await page.shot("07g-chosen-grid");
    log("three servers chosen with Ctrl+click opened as a grid from their menu");

    // A plain click chooses one again.
    await click("Picked 3");
    const one = await page.waitFor("one server selected", `(() => { const s = ${SELECTED}; return s.length === 1 && s; })()`);
    if (one[0] !== "Picked 3") throw new Error(`a plain click did not choose one again: ${one.join()}`);
    const name = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true]').textContent.trim()`);
    await page.closeTab(name.match(/Picked \d/)?.[0] ?? name, { asks: true });
    await page.waitFor("the grid's tab closed", `${TABS} === ${tabsBefore}`);
  } finally {
    rmSync(picked, { recursive: true, force: true });
  }
  await page.waitFor("the picked folder gone from the tree", `!(${ROW("picked")})`);
}

/** SSH-139 (WORK-11): the command runner, from the palette, runs one line on the server ticked
 *  after showing the line it gets, and its table shows how it ended, with its output. */
async function runner(page) {
  const setValue = async (label, value) => {
    const field = await page.field(label);
    await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(field)});
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(value)});
      e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  };
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  await driver.typeInto(await page.mark("the palette's field", `document.querySelector('dialog[open] .palette-search')`), "run a command");
  const entry = await page.mark(
    "the palette's runner",
    `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith('Run a command on several servers'))`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(entry)}).click()`);
  await page.waitForDialog("Run a command on several servers");
  await setValue("Filter servers", "Smoke password");
  const box = await page.mark(
    "the server's box",
    `[...document.querySelectorAll('dialog[open] .runner-server')].find((e) => e.textContent.startsWith('Smoke password'))?.querySelector('input')`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(box)}).click()`);
  await setValue("Command", "echo runner-${server.port}");
  await page.clickButton("Review");
  const sent = `echo runner-${config.port}`;
  await page.waitFor(
    "the line the server gets",
    `[...document.querySelectorAll('dialog[open] .snippet-preview-line')].map((e) => e.textContent).join('|') === ${JSON.stringify(sent)}`,
  );
  await page.shot("05o-runner-review");
  await page.clickButton("Run it (1)");
  const ROW = `[...document.querySelectorAll('dialog[open] .runner-row')].find((r) => r.querySelector('.runner-name')?.textContent === 'Smoke password')`;
  await page.waitFor("the server's result", `${ROW}?.querySelector('.runner-state')?.textContent === 'Succeeded'`);
  const exit = await driver.evaluate(`${ROW}.children[2].textContent`);
  if (exit !== "0") throw new Error(`the runner's exit status says ${exit}`);
  const output = await page.mark("the row's Output", `${ROW}.querySelector('button')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(output)}).click()`);
  await page.waitFor(
    "the server's output",
    `(document.querySelector('dialog[open] .runner-output-text')?.textContent ?? '').includes(${JSON.stringify(`runner-${config.port}`)})`,
  );
  await page.shot("05p-runner-results");
  await page.clickButton("Close");
  await page.waitFor("the runner closed", `!document.querySelector('dialog[open]')`);
  log("the runner showed the line, ran it and showed its result and output");
}

/** SSH-149 (SSH-48): settings saved in one window apply at once in another, and in the session
 *  already open, without reopening it or restarting. */
async function settingsLive(page) {
  // Its label counts the windows opened before it: the moving step's, when it ran.
  const second = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('open_window', { tabs: [] })`);
  await page.waitFor("a second window", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 1)`);
  const TERMINAL = `document.querySelector('.tab-panel:not([hidden]) .terminal-host')`;
  const FONT = `getComputedStyle(document.querySelector('.tab-panel:not([hidden]) .xterm-rows')).fontSize`;
  const before = await driver.evaluate(`({ theme: document.documentElement.dataset.theme, font: ${FONT} })`);
  const other = before.theme === "dark" ? "light" : "dark";
  await saveSettings({ theme: other, fontSize: 17, scrollbar: false });
  await page.waitFor("the open terminal's new font size", `${FONT} === '17px'`);
  await page.waitFor("its scrollbar hidden", `${TERMINAL}.dataset.scrollbar === 'hidden'`);
  await page.waitFor("this window's new theme", `document.documentElement.dataset.theme === '${other}'`);
  // The other window hears the change on its own, a moment later: wait for it there, however
  // slow the machine (a window still opening reads the settings again once it listens).
  let there = null;
  const deadline = Date.now() + 20_000;
  while (there !== other && Date.now() < deadline) {
    there = await driver.evaluateIn(second, "document.documentElement.dataset.theme");
    if (there !== other) await new Promise((done) => setTimeout(done, 200));
  }
  if (there !== other) throw new Error(`the other window kept its theme: ${there}, not ${other}`);
  await page.shot("05i-settings-live");
  log(`the theme ${before.theme} → ${other} and the font ${before.font} → 17px applied in both windows and the open session`);
  await saveSettings({ theme: "system", fontSize: 13, scrollbar: true });
  await page.waitFor("the settings back", `${FONT} === '13px' && !${TERMINAL}.dataset.scrollbar`);
  await driver.evaluateIn(second, `(window.__TAURI_INTERNALS__.invoke('close_window'), true)`);
  await page.waitFor("the second window closed", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 0)`);
}

/** SSH-307 (TERM-15): asked to tell when a session finishes, its tab waits with a bell while the
 *  command runs and says "Finished" once the shell marks its end (OSC 133, written here by the
 *  command itself), because the person is on another tab; looking at it takes the mark down. The
 *  tab in front is never marked. The page is told whether its window has the focus, so the step
 *  does not depend on the real one. */
async function tellWhenDone(page) {
  const TABS = `[...document.querySelectorAll('.tab')]`;
  const GO = "/tmp/spelaionssh-smoke-tell";
  const tabs = await driver.evaluate(`${TABS}.length`);
  // The two tabs by their own ids: the copy goes right after the one it copies, wherever that is.
  const first = await driver.evaluate(`${TABS}.map((t) => t.querySelector('[role=tab]')).find((t) => t.textContent.includes("Smoke password")).id`);
  const tabOf = (id) => `document.getElementById(${JSON.stringify(id)})?.closest('.tab')`;
  const bringToFront = async (id) => {
    await driver.evaluate(`(document.getElementById(${JSON.stringify(id)}).click(), true)`);
    await page.waitFor("that tab in front", `${tabOf(id)}?.dataset.active === 'true'`);
  };
  await driver.evaluate(`(Object.defineProperty(document, 'hasFocus', { configurable: true, value: () => true }), window.dispatchEvent(new Event('focus')))`);
  try {
    await tabMenu(page, "Smoke password", "Duplicate");
    await page.waitFor("the copy in a tab of its own", `${TABS}.length === ${tabs + 1}`);
    await page.waitForStatus("Connected");
    const copy = await driver.evaluate(`document.querySelector('.tab[data-active="true"] [role=tab]').id`);
    if (copy === first) throw new Error("the copy did not come to the front");
    if (await driver.evaluate(`!!document.querySelector('.tab-watched, .tab-told')`)) throw new Error("a tab is marked before anything was asked");
    await fromPalette(page, "Tell me when the session finishes");
    await page.waitFor("the bell on the tab asked about, and on no other", `!!${tabOf(copy)}.querySelector('.tab-watched') && document.querySelectorAll('.tab-watched').length === 1`);

    // It runs until the other tab's session says so: nothing here depends on how long a step takes.
    await page.typeInTerminal(`rm -f ${GO}; printf '\\033]133;C\\007'; echo smoke-running; until [ -e ${GO} ]; do sleep 1; done; rm -f ${GO}; printf '\\033]133;D;0\\007'`);
    await page.waitForTerminal("smoke-running");
    await bringToFront(first);
    if (!(await driver.evaluate(`!!${tabOf(copy)}.querySelector('.tab-watched')`))) throw new Error("it told before the command ended");
    await page.typeInTerminal(`touch ${GO}`);
    await page.waitFor("the other tab says it finished", `${tabOf(copy)}.querySelector('.tab-told')?.textContent === 'Finished'`);
    if (await driver.evaluate(`document.querySelectorAll('.tab-told, .tab-watched').length !== 1`)) throw new Error("another tab is marked too");
    await page.accessible("a tab that says its session finished");
    await page.shot("05t-told");

    await bringToFront(copy);
    await page.waitFor("the mark gone once looked at", `!document.querySelector('.tab-told, .tab-watched')`);
    await page.typeInTerminal("exit");
    await page.waitFor("the copy's tab closed", `${TABS}.length === ${tabs}`);
    await page.waitForStatus("Connected");
    log("a session out of view told that its command finished, once, and looking at it took the mark down");
  } finally {
    await driver.evaluate(`(delete document.hasFocus, window.dispatchEvent(new Event('focus')))`);
  }
}

/** SSH-306 (TERM-14): a rule turned on in Settings' Highlighting, and a pattern added there, mark
 *  the output of the session already open in their tones, with its text as it was; a pattern that
 *  is not one is refused where it is written; the server's own choice of none wins over the
 *  settings. */
async function highlighting(page) {
  const LINE = "ERROR took 1532 ms";
  // What each marked part of the line's output says and its background, from the DOM renderer's
  // cells: a decorated cell has its colors in its own style.
  const MARKED = `(() => {
    const row = [...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].filter((r) => r.textContent.trim() === ${JSON.stringify(LINE)}).at(-1);
    if (!row) return null;
    const parts = [];
    for (const span of row.querySelectorAll('span')) {
      const color = span.style.backgroundColor;
      if (!color) continue;
      const last = parts.at(-1);
      if (last && last.color === color && last.next === span) last.text += span.textContent;
      else parts.push({ text: span.textContent, color });
      parts.at(-1).next = span.nextElementSibling;
    }
    return parts.map((part) => part.text + ' ' + part.color).join('|');
  })()`;
  const tone = (name) => driver.evaluate(`(() => { const e = document.createElement('span');
    e.style.color = getComputedStyle(document.documentElement).getPropertyValue('--tone-${name}-soft'); document.body.append(e);
    const color = getComputedStyle(e).color; e.remove(); return color; })()`);
  const openRules = async () => {
    await page.clickButton("Settings", { label: true });
    await page.clickButton("Highlighting");
    await page.waitForDialog("Words and patterns that stand out");
  };
  const closeSettings = async () => {
    await page.clickButton("Close settings", { label: true });
    await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
  };
  const RULE = (text) => `[...document.querySelectorAll('dialog[open] .host-row')].find((r) => r.querySelector('.highlight-sample')?.textContent === ${JSON.stringify(text)})`;
  const PATTERN = "\\b\\d+ ms\\b";

  await page.typeInTerminal(`echo ${LINE}`);
  await page.waitForTerminal(LINE);
  const plain = await driver.evaluate(MARKED);
  if (plain !== "") throw new Error(`with every rule off, something is marked: ${plain}`);

  await openRules();
  await page.accessible("Settings' Highlighting");
  const box = await page.mark("the ERROR rule's box", `${RULE("ERROR")}?.querySelector('input')`);
  if (await driver.evaluate(`document.querySelector(${JSON.stringify(box)}).checked`)) throw new Error("the ERROR rule starts turned on");
  await driver.evaluate(`document.querySelector(${JSON.stringify(box)}).click()`);
  await page.waitFor("the ERROR rule on", `${RULE("ERROR")}?.querySelector('input').checked`);
  await page.clickButton("Add rule");
  await page.select("Matches", "pattern");
  await page.fill("Pattern", "(ms");
  await page.select("Color", "blue");
  await page.clickButton("Save rule");
  await page.waitFor("the pattern refused, saying where", `document.querySelector('dialog[open] .field-error')?.textContent.includes('at character 1 is never closed')`);
  await page.fill("Pattern", PATTERN);
  await page.clickButton("Save rule");
  await page.waitFor("the pattern in the list", `!!${RULE(PATTERN)}`);
  await page.shot("05r-highlighting-settings");
  await closeSettings();
  const expected = `ERROR ${await tone("red")}|1532 ms ${await tone("blue")}`;
  await page.waitFor("the output already there marked by both rules", `(${MARKED}) === ${JSON.stringify(expected)}`);
  await page.shot("05s-highlighted");
  log(`the open session's line is marked: ${expected}`);

  // The other theme's tones, at once.
  const theme = await driver.evaluate(`document.documentElement.dataset.theme`);
  await saveSettings({ theme: theme === "dark" ? "light" : "dark" });
  await page.waitFor("the other theme", `document.documentElement.dataset.theme !== ${JSON.stringify(theme)}`);
  const other = `ERROR ${await tone("red")}|1532 ms ${await tone("blue")}`;
  if (other === expected) throw new Error("the two themes have the same tones");
  await page.waitFor("the marks in the other theme's tones", `(${MARKED}) === ${JSON.stringify(other)}`);
  await page.shot("05t-highlighted-other-theme");
  await saveSettings({ theme: "system" });
  await page.waitFor("the theme back", `document.documentElement.dataset.theme === ${JSON.stringify(theme)}`);

  // The server's own choice, in its editor: nothing, then as in Settings again.
  const choose = async (choice) => {
    const row = await page.mark("the server's row", `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith('Smoke password'))`);
    await driver.evaluate(`document.querySelector(${JSON.stringify(row)}).click()`);
    await driver.evaluate(`document.querySelector('.connection-tree').dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true, cancelable: true }))`);
    await page.waitFor("the server's editor", `!!document.querySelector('dialog[open] [role=tablist]')`);
    await page.clickButton("Terminal");
    await page.select("Highlighting", choice);
    if (choice === "none") await page.shot("05u-highlighting-server");
    await page.clickButton("Save connection");
    await page.waitFor("the editor closed", `!document.querySelector('dialog[open]')`);
  };
  // The server is edited from the tree: the side panel is shown if an earlier step hid it.
  const hidden = await driver.evaluate(`!document.querySelector('#connections-panel')`);
  if (hidden) {
    await fromPalette(page, "Hide or show the side panel");
    await page.waitFor("the side panel", `!!document.querySelector('#connections-panel .connection-tree')`);
  }
  await choose("none");
  await page.waitFor("nothing marked for this server", `(${MARKED}) === ''`);
  await choose("default");
  await page.waitFor("the settings' rules again", `(${MARKED}) === ${JSON.stringify(expected)}`);
  if (hidden) {
    await fromPalette(page, "Hide or show the side panel");
    await page.waitFor("the side panel hidden again", `!document.querySelector('#connections-panel')`);
  }

  // Every rule off or gone again, for the steps that follow.
  await openRules();
  await page.clickButton(`Delete the rule ${PATTERN}`, { label: true });
  await page.waitForDialog("Delete this rule?");
  await page.clickButton("Delete rule");
  await page.waitFor("the pattern deleted", `!${RULE(PATTERN)} && !!${RULE("ERROR")}`);
  const again = await page.mark("the ERROR rule's box", `${RULE("ERROR")}?.querySelector('input')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(again)}).click()`);
  await page.waitFor("the ERROR rule off", `${RULE("ERROR")}?.querySelector('input').checked === false`);
  await closeSettings();
  await page.waitFor("nothing marked", `(${MARKED}) === ''`);
  log("the server's own choice won over the settings, and nothing is marked with the rules off");
}

/** SSH-196: the servers named have a dot on their icon (and the tab in front, connected, has its
 *  green one), each says "Connected" in its icon's name and its tooltip, every other server has
 *  no dot and says "Not connected", and the panel's last line counts the open sessions. */
async function connectedDots(current, names, what) {
  // The servers' rows: a cluster entry's (SSH-199) has no session to be connected.
  const read = `[...document.querySelectorAll('[role=treeitem]')].filter((row) => row.id.startsWith('tree-server') && row.querySelector('.connection-icon')).map((row) => ({
    name: row.querySelector('.connection-name').textContent,
    dot: !!row.querySelector('.connection-icon .status-dot'),
    said: row.querySelector('.connection-icon').getAttribute('aria-label'),
    title: row.title,
  }))`;
  const wanted = JSON.stringify(names);
  await current.waitFor(`the dots ${what}`, `(() => {
    const rows = ${read};
    const names = ${wanted};
    return rows.length > 0 && rows.every((row) => row.dot === names.includes(row.name));
  })()`);
  const rows = await driver.evaluate(read);
  for (const row of rows) {
    const said = names.includes(row.name) ? "Connected" : "Not connected";
    if (row.said !== said || !row.title.endsWith(`: ${said}`)) throw new Error(`${row.name} says something else ${what}: ${JSON.stringify(row)}`);
  }
  const footer = await driver.evaluate(`document.querySelector('.tree-footer')?.textContent ?? null`);
  if (footer !== `Open sessions: ${names.length}`) throw new Error(`the panel's last line says ${JSON.stringify(footer)} ${what}`);
  if (names.length > 0) {
    const tabDot = await driver.evaluate(`document.querySelector('.tab[data-active=true] .session-icon .status-dot')?.dataset.dot ?? null`);
    if (tabDot !== "connected") throw new Error(`the tab in front shows ${JSON.stringify(tabDot)} for its dot ${what}`);
  }
  log(`dots ${what}: ${rows.filter((row) => row.dot).map((row) => row.name).join(", ") || "none"}`);
}

/** SSH-172 (SSH-55, FILE-4): the transfer queue is the app's, so every window shows it. A
 *  download started in the first window, paused there, is shown in a second window and
 *  cancelled from it; "Clear finished" in the second clears both. */
async function transfersTwoWindows(page) {
  await page.typeInTerminal(SHELL.bigFile);
  await page.waitForTerminal("big-made-42");
  await fromPalette(page, "Show or hide the server's files");
  // Where it goes, as the app says: one a run before left is removed first.
  const handle = await page.mark("the transfers panel's button", `document.querySelector('button[aria-controls="transfers-panel"]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(handle)}).click(), true)`);
  await page.waitFor("the transfers panel", `document.getElementById('transfers-panel') !== null`);
  const place = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('download_place', { remote: ${JSON.stringify(BIG_FILE)} })`);
  const local = place.local;
  rmSync(local, { force: true });
  // Downloaded from the row's menu, and paused as soon as its row has a Pause button.
  await page.openMenu("the big file in the server's files", serverFileRow(BIG_FILE));
  const download = await page.mark("the menu's Download", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === 'Download')`);
  const paused = await driver.evaluate(`new Promise((done) => {
    document.querySelector(${JSON.stringify(download)}).click();
    const until = Date.now() + 15000;
    const look = () => {
      const pause = document.querySelector('#transfers-panel button[aria-label=${JSON.stringify(`Pause ${BIG_FILE}`)}]');
      if (pause) { pause.click(); done(true); } else if (Date.now() > until) done(false); else setTimeout(look, 10);
    };
    look();
  })`);
  if (!paused) throw new Error("the download never showed a Pause button");
  const STATE = `[...document.querySelectorAll('#transfers-panel .transfer')].find((e) => e.textContent.includes(${JSON.stringify(BIG_FILE)}))?.textContent ?? ''`;
  await page.waitFor("the download paused in the first window", `(${STATE}).includes('Paused at')`);
  await routeReadsWhole(page, BIG_FILE, "", local);

  await driver.evaluate(`(window.__TAURI_INTERNALS__.invoke('open_window', { tabs: [] }), true)`);
  const others = await page.waitFor("a second window", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 1 && w)`);
  const second = others[0].label;
  await driver.switchTo(second);
  const there = await page.mark("the second window's transfers button", `document.querySelector('button[aria-controls="transfers-panel"]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(there)}).click(), true)`);
  await page.waitFor("the paused download shown in the second window", `(${STATE}).includes('Paused at')`);
  const cancel = await page.mark("its Cancel button", `document.querySelector('#transfers-panel button[aria-label=${JSON.stringify(`Cancel ${BIG_FILE}`)}]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(cancel)}).click(), true)`);
  await page.waitFor("the download cancelled in the second window", `(${STATE}).includes('Cancelled')`);
  await page.shot("05j-transfers-second-window");
  await driver.switchTo("main");
  await page.waitFor("the download cancelled in the first window too", `(${STATE}).includes('Cancelled')`);
  await driver.switchTo(second);
  const clear = await page.mark("Clear finished", `document.querySelector('#transfers-panel button[aria-label="Clear finished"]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(clear)}).click(), true)`);
  await page.waitFor("the second window's list cleared", `document.querySelectorAll('#transfers-panel .transfer').length === 0`);
  await driver.evaluate(`(window.__TAURI_INTERNALS__.invoke('close_window'), true)`);
  await driver.switchTo("main");
  await page.waitFor("the second window closed", `window.__TAURI_INTERNALS__.invoke('other_windows').then((w) => w.length === 0)`);
  await page.waitFor("the first window's list cleared too", `document.querySelectorAll('#transfers-panel .transfer').length === 0`);
  log("a download started and paused in one window was cancelled from another, and cleared in both");

  // As it was: the connections in the side panel, no files panel, no big file anywhere.
  const connections = await page.mark("the connections button", `document.querySelector('button[aria-controls="connections-panel"]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(connections)}).click(), true)`);
  await fromPalette(page, "Show or hide the server's files");
  await page.waitFor("the files panel hidden", `!document.querySelector('.tab-panel:not([hidden]) .files')`);
  rmSync(local, { force: true });
  await page.typeInTerminal(SHELL.bigGone);
  await page.waitForTerminal("big-gone-42");
}

/** Waits until the app has ended, or fails after `ms`. */
async function ended(what, ms = 20_000) {
  const deadline = Date.now() + ms;
  while (!(await driver.ended()) && Date.now() < deadline) await new Promise((done) => setTimeout(done, 200));
  if (!(await driver.ended())) throw new Error(`the app did not end: ${what}`);
}

/** The app again, with the same folders: a new driver and page, the old ones dropped. */
async function relaunch() {
  await driver.quit().catch(() => {});
  driver = await launch();
  page = new Page(driver, log, config.artifacts);
  await page.waitFor("the connections", `document.querySelectorAll('[role=treeitem]').length > 0`);
  return page;
}

/** The tab in front shows two panes waiting to connect, and the core has no session at all. */
async function twoPanesWaiting(current, what) {
  await current.waitFor(`two panes waiting to connect ${what}`, `document.querySelectorAll('.tab-panel:not([hidden]) .pane').length === 2 && document.querySelectorAll('.tab-panel:not([hidden]) .session-waiting').length === 2`);
  const sessions = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('list_sessions').then((s) => s.length)`);
  if (sessions !== 0) throw new Error(`${sessions} sessions were opened by themselves ${what}`);
}

/** SSH-46 (WORK-6): the app closed by the person comes back with its tab and both its panes,
 *  each waiting to connect; and after a crash nothing connects by itself, even with the
 *  setting that asks for it. Returns the page of the app as it runs at the end. */
async function restoreAfterRestart(current) {
  // A known layout in front: "Smoke password", split to the right (a second session of the
  // same connection asks nothing, ADR-021).
  await current.open("Smoke password");
  await current.waitForDialog("Password");
  await current.answerSecret(config.password, "Log in");
  await current.waitForStatus("Connected");
  await driver.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '+', altKey: true, shiftKey: true, bubbles: true }))`);
  await current.waitFor("the second pane connected", `document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host').length === 2`);
  // The layout is saved once it stays still for a moment.
  await new Promise((done) => setTimeout(done, 1500));
  // The person closes the window: its live sessions ask first, then the app ends.
  await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event: 'window-close-requested', payload: null }).then(() => true)`);
  await current.waitFor("the question before closing live sessions", `document.querySelector('dialog[open]')?.innerText`);
  const confirm = await current.mark("the confirmation's action", `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(confirm)}).click(), true)`).catch(() => {});
  await ended("after its last window closed");
  log("the app ended as the person closed it");

  let again = await relaunch();
  await twoPanesWaiting(again, "after a normal close, with the setting off");
  await again.shot("19-restored-waiting");
  log("the split tab came back, both panes waiting to connect, no session opened");

  // The setting asks for the tabs to connect; then the app is killed, as a crash would.
  await saveSettings({ reopenSessions: true });
  await new Promise((done) => setTimeout(done, 1500));
  await driver.killApp();
  await ended("after it was killed");
  again = await relaunch();
  await twoPanesWaiting(again, "after a crash, with the setting on");
  log("after a crash nothing connected by itself, though the setting asks for it");

  // A waiting pane connects when the person asks: its password is asked again.
  const connect = await again.mark("a pane's Connect button", `document.querySelector('.tab-panel:not([hidden]) .session-waiting button')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(connect)}).click(), true)`);
  await again.waitForDialog("Password");
  await again.clickButton("Cancel");
  await saveSettings({ reopenSessions: false });
  return again;
}

/** SSH-414: asked to close by the system, a window whose page is alive leaves it to the page, which
 *  asks about its live session and may take its time; one whose page has died closes all the same.
 *  What the other windows have open stays: their sessions, and a tab moved to the dead window,
 *  which no page took. The dead window's own tabs go to another one (SSH-417). With its last
 *  window, page dead too, the app ends. Returns the page of the app started again. */
async function deadPagesWindows(current) {
  const invoke = (command, args = {}) => `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`;
  const sessions = () => driver.evaluate(`${invoke("list_sessions")}.then((all) => all.map((s) => s.session).join())`);
  const tabs = () => driver.evaluate(`document.querySelectorAll('[role=tab]').length`);
  const before = await tabs();
  await fromPalette(current, "New local shell");
  await current.waitFor("the local shell's tab", `document.querySelectorAll('[role=tab]').length === ${before + 1}`);
  await localAnswers(current, `document.querySelector('.tab-panel:not([hidden]) .terminal-host')`);
  const open = await sessions();
  /** Another window, titled `title`, whose page closes it. Its page says so as it starts, and is
   *  made to say it again: nothing on it shows when it did. */
  const openSecond = async (title) => {
    const label = await driver.evaluate(invoke("open_window", { tabs: [] }));
    await driver.evaluateIn(label, `new Promise((done) => { const look = () => (document.querySelector('.welcome') ? done(true) : setTimeout(look, 100)); look(); })`);
    await driver.evaluateIn(label, invoke("page_closes_window"));
    await driver.evaluateIn(label, invoke("set_window_title", { title }));
    return label;
  };

  // Alive: the question comes, and waits for the person longer than a dead page is waited for.
  await driver.evaluate(invoke("set_window_title", { title: "smoke alive" }));
  await driver.askToClose("smoke alive");
  await current.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
  await new Promise((done) => setTimeout(done, 8_000));
  if (await driver.ended()) throw new Error("the window closed while its page was asking");
  await current.waitFor("the question still there", `document.querySelector('dialog[open]')?.innerText`);
  await current.clickButton("Cancel");
  await current.waitFor("the question gone", `!document.querySelector('dialog[open]')`);
  log("a window whose page is alive asked before it closed, and stayed once refused");

  // Alive and with nothing open: it closes, and only it. The window left is asked nothing.
  const empty = await openSecond("smoke empty");
  await driver.askToClose("smoke empty");
  await current.waitFor(`the window "${empty}" closed`, `${invoke("other_windows")}.then((others) => others.length === 0)`);
  if (await driver.evaluate(`!!document.querySelector('dialog[open]')`)) throw new Error("the request to close a window reached another one");
  log("a window asked to close did, and the other was not asked");

  // Dead, with another window open.
  await driver.killPage(await openSecond("smoke dead"));
  await current.openMenu("the tab in front", `document.querySelector('[role=tab][aria-selected=true]')`);
  await current.act("the menu's Move to the dead window", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.startsWith('Move to smoke dead'))`, "(e) => e.click()");
  await current.waitFor("the tab gone to the dead window", `document.querySelectorAll('[role=tab]').length === ${before}`);
  await driver.askToClose("smoke dead");
  await current.waitFor("the dead window closed", `${invoke("other_windows")}.then((others) => others.length === 0)`);
  await current.waitFor("the tab no page took, back in the window that is left", `document.querySelectorAll('[role=tab]').length === ${before + 1}`);
  if ((await sessions()) !== open) throw new Error(`the sessions changed: ${open} became ${await sessions()}`);
  await current.waitFor("the shell's screen, as it was", `${rows()}.some((r) => r.trim() === ${JSON.stringify(localCommand().expect)})`);
  log("the window whose page had died closed, and the other kept its session and the tab moved to it");

  // Dead, with tabs of its own (SSH-417): one that came to it and one opened there, which the
  // person named, go to the window that is left; a session that no page showed ends.
  const owner = await openSecond("smoke owner");
  await moveToOtherWindow(current, owner);
  await fromPalette(current, "New local shell");
  await current.waitFor("the other window's own shell", `document.querySelectorAll('[role=tab]').length === 2`);
  const own = `document.querySelector('[role=tab][aria-selected=true]')`;
  await current.openMenu("the tab in front", own);
  await current.act("the menu's Rename", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === 'Rename…')`, "(e) => e.click()");
  const field = await current.mark("the tab's name field", `document.querySelector('dialog[open] input')`);
  await driver.typeInto(field, "smoke named");
  await driver.pressEnter(field);
  await current.waitFor("the tab's new name", `${own}?.textContent.includes('smoke named')`);
  const shown = (await sessions()).split(",").sort().join();
  const unseen = await driver.evaluate(`${invoke("open_local_shell", { size: { cols: 80, rows: 24 } })}.then((opened) => opened.session)`);
  await driver.switchTo("main");
  if (!(await sessions()).split(",").includes(String(unseen))) throw new Error("the session with no tab did not open");
  // Only now: its page titled it after the tab in front.
  await driver.evaluateIn(owner, invoke("set_window_title", { title: "smoke owner" }));
  await driver.killPage(owner);
  await driver.askToClose("smoke owner");
  await current.waitFor("the window with tabs closed", `${invoke("other_windows")}.then((others) => others.length === 0)`);
  await current.waitFor("the dead window's tabs in the one that is left", `document.querySelectorAll('[role=tab]').length === ${before + 2}`);
  await current.waitFor("only the sessions with a tab", `${invoke("list_sessions")}.then((all) => all.map((s) => String(s.session)).sort().join() === ${JSON.stringify(shown)})`);
  const named = `[...document.querySelectorAll('[role=tab]')].find((tab) => tab.textContent.includes('smoke named'))`;
  await current.act("the tab the person named, with its name", named, "(e) => e.click()");
  const terminal = `document.querySelector('.tab-panel:not([hidden]) .terminal-host')`;
  await localAnswers(current, terminal);
  // More than a session sends to a view that does not draw it (1 MiB): the dead page's must be
  // gone, or the shell stops here for ever.
  const flood = windows ? "1..12000 | ForEach-Object { 'x' * 100 }" : "yes $(printf 'x%.0s' $(seq 100)) | head -n 12000";
  const input = await current.mark("the shell's input", `${terminal}?.querySelector('.xterm-helper-textarea')`);
  await driver.typeInto(input, flood);
  await driver.pressEnter(input);
  await current.waitFor("the long output", `${rows()}.some((r) => r.startsWith('xxxxxxxxxx'))`);
  await localAnswers(current, terminal);
  log("the tabs of the window whose page had died went to the other, their shells going on, and the session with no tab ended");

  // Dead, and the last one.
  await driver.evaluate(invoke("set_window_title", { title: "smoke last" }));
  await driver.killPage("main");
  await driver.askToClose("smoke last");
  await ended("its last window's page had died, and it was asked to close");
  log("the app ended with its last window, whose page had died");
  return relaunch();
}

/** Whether something listens at `host`:`port`, within a second. */
function listening(host, port) {
  return new Promise((done) => {
    const socket = connect({ host, port: Number(port) });
    const end = (answer) => {
      socket.destroy();
      done(answer);
    };
    socket.setTimeout(1000, () => end(false));
    socket.once("connect", () => end(true));
    socket.once("error", () => end(false));
  });
}

/** SSH-219: a host known by its classical key gains the post-quantum one its server proves. The
 *  session, to the hybrid server's listener with both keys (SMOKE_HYBRID_BOTH, by default the
 *  port after SMOKE_HYBRID's), offers the key and says which SpelaionDB versions will refuse the
 *  host; nothing is written until "Add the key", which leaves the old line and adds the new one
 *  after it. The next session uses the new key and is offered nothing. */
async function gainedHostKey(page) {
  const [first, firstPort] = (process.env.SMOKE_HYBRID ?? "127.0.0.1:24270").split(":");
  const [host, port] = (process.env.SMOKE_HYBRID_BOTH ?? `${first}:${Number(firstPort) + 1}`).split(":");
  const publicKey = (kind) => join(keys, "hostkeys", "hybrid", `ssh_host_${kind}_key.pub`);
  if (!(await listening(host, port)) || !existsSync(publicKey("ed25519"))) {
    log(`SKIPPED: no server with both host keys answers at ${host}:${port} with its keys in ${keys} (SMOKE_HYBRID_BOTH, SMOKE_KEYS)`);
    return;
  }
  const name = hostName(host, port);
  const line = (kind) => `${name} ${readFileSync(publicKey(kind), "utf8").split(/\s+/).slice(0, 2).join(" ")}`;
  const knownHosts = join(dirs.personal, "known_hosts");
  const pinned = () => readFileSync(knownHosts, "utf8").split("\n").filter((l) => l.startsWith(`${name} `));
  const before = existsSync(knownHosts) ? readFileSync(knownHosts, "utf8") : "";
  writeFileSync(knownHosts, `${before}${before === "" || before.endsWith("\n") ? "" : "\n"}${line("ed25519")}\n`);
  writeFileSync(
    join(dirs.personal, "servers", "gains.toml"),
    `schema_version = 1\nname = "Smoke gains"\nhost = "${host}"\nport = ${port}\nuser = "spelaion"\nauth = ["key"]\nidentity_file = '${join(keys, "id_ed25519")}'\n`,
  );
  await page.waitFor("the server in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke gains'))`);
  await page.open("Smoke gains");
  await page.waitForStatus("Connected");
  const banner = `document.querySelector('.tab-panel:not([hidden]) .host-key-offer')`;
  const said = await page.waitFor("the offer of the proven key", `${banner}?.innerText`);
  if (!said.includes("post-quantum host key, SHA256:") || !said.includes("SpelaionDB versions older than 0.21.0 will refuse the host")) {
    throw new Error(`the offer does not say what adding the key does: ${said}`);
  }
  if (JSON.stringify(pinned()) !== JSON.stringify([line("ed25519")])) {
    throw new Error(`a key was written before the person added it: ${JSON.stringify(pinned())}`);
  }
  await page.shot("17c-host-key-offer");
  await page.clickButton("Add the key");
  await page.waitFor("the offer gone once the key is added", `!${banner}`);
  if (JSON.stringify(pinned()) !== JSON.stringify([line("ed25519"), line("mldsa44_ed25519")])) {
    throw new Error(`the key was not added beside the old one: ${JSON.stringify(pinned())}`);
  }
  await page.closeTab("Smoke gains");
  await page.open("Smoke gains");
  await page.waitForStatus("Connected");
  const indicator = `document.querySelector('.tab-panel:not([hidden]) .session-status .session-exchange')`;
  await page.waitFor("the new key in the next session's padlock", `${indicator}?.title.includes('Host key: ssh-mldsa44-ed25519, post-quantum')`);
  if (await driver.evaluate(`!!${banner}`)) throw new Error("a key already pinned is offered");
  await page.closeTab("Smoke gains");
}

/** SSH-221, SSH-283: a session to testing/docker's hybrid server (SMOKE_HYBRID, 127.0.0.1:24270
 *  by default), a new host. Its first-use question says its key is a post-quantum hybrid one, and
 *  once trusted the app's own `known_hosts` pins that key. Its padlock is green (OpenSSH 10.6
 *  agrees a post-quantum exchange), and pointed at, it names the host key as post-quantum and
 *  testing/docker's classical key as not, so the session is not post-quantum throughout. Where
 *  no such server answers (the Windows runner) it says it was skipped. */
async function hybridHostKey(page) {
  const [host, port] = (process.env.SMOKE_HYBRID ?? "127.0.0.1:24270").split(":");
  const pub = join(keys, "hostkeys", "hybrid", "ssh_host_mldsa44_ed25519_key.pub");
  if (!(await listening(host, port)) || !existsSync(pub)) {
    log(`SKIPPED: no hybrid host key server answers at ${host}:${port} with its key in ${keys} (SMOKE_HYBRID, SMOKE_KEYS)`);
    return;
  }
  const hybridKey = readFileSync(pub, "utf8").split(/\s+/).slice(0, 2).join(" ");
  const knownHosts = join(dirs.personal, "known_hosts");
  const line = `${hostName(host, port)} ${hybridKey}`;
  const key = join(keys, "id_ed25519");
  writeFileSync(
    join(dirs.personal, "servers", "hybrid.toml"),
    `schema_version = 1\nname = "Smoke hybrid"\nhost = "${host}"\nport = ${port}\nuser = "spelaion"\nauth = ["key"]\nidentity_file = '${key}'\n`,
  );
  await page.waitFor("the hybrid server in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke hybrid'))`);
  await page.open("Smoke hybrid");
  const prompt = await page.waitForDialog("Trust this server's key?");
  if (!/ssh-mldsa44-ed25519 \(post-quantum hybrid\) SHA256:/.test(prompt)) {
    throw new Error(`the question does not say the key is a post-quantum hybrid one: ${prompt}`);
  }
  await page.shot("17a-hybrid-unknown-host");
  await page.clickButton("Trust and connect");
  await page.waitForStatus("Connected");
  const pinned = readFileSync(knownHosts, "utf8").split("\n").filter((l) => l.startsWith(`${hostName(host, port)} `));
  if (pinned.length !== 1 || pinned[0] !== line) {
    throw new Error(`the app's known_hosts does not pin the hybrid key alone: ${JSON.stringify(pinned)}`);
  }
  const indicator = `document.querySelector('.tab-panel:not([hidden]) .session-status .session-exchange')`;
  await page.waitFor("the hybrid session's padlock", `!!${indicator}`);
  const exchange = await driver.evaluate(`(() => {
    const indicator = ${indicator};
    return { tone: indicator.dataset.tone, label: indicator.getAttribute('aria-label'), title: indicator.title };
  })()`);
  const [said, hop, ...more] = exchange.title.split("\n");
  if (
    exchange.tone !== "postQuantum" || exchange.label !== "Post-quantum key exchange" ||
    !said.startsWith("Every key exchange is post-quantum: ") ||
    !hop?.includes(". Host key: ssh-mldsa44-ed25519, post-quantum. ") ||
    !hop.endsWith(". Your login: key ssh-ed25519, not post-quantum.") ||
    // A classical key of the person's: not post-quantum throughout, and never said to be.
    more.length > 0
  ) {
    throw new Error(`the hybrid host key's padlock says something else: ${JSON.stringify(exchange)}`);
  }
  log(`hybrid host key: ${hop}`);
  await page.shot("17b-hybrid-host-key");
  await page.closeTab("Smoke hybrid");
}

/** Once React has run the effects of what is on screen (they run after it is drawn), `null`
 *  when the element matching `selector` has the focus; else what has it, for the error. */
async function focusElsewhere(selector) {
  await driver.evaluate(`new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => done(true)))))`);
  return driver.evaluate(`(() => { const e = document.activeElement; return e?.matches(${JSON.stringify(selector)}) ? null : e ? e.tagName + '.' + e.className : 'nothing'; })()`);
}

/** SSH-95: a host's containers in the panel beside its session, and a container's shell opened
 *  from it with the keyboard, in a pane beside the host's. Against testing/docker's dockerhost
 *  (SMOKE_DOCKER, 127.0.0.1:24250 by default); where none answers (the Windows runner) it says
 *  it was skipped. */
async function containersPanel(page) {
  const [host, port] = (process.env.SMOKE_DOCKER ?? "127.0.0.1:24250").split(":");
  if (!(await listening(host, port))) {
    log(`SKIPPED: no host of containers answers at ${host}:${port} (SMOKE_DOCKER)`);
    return;
  }
  const key = join(keys, "id_ed25519");
  writeFileSync(
    join(dirs.personal, "servers", "docker.toml"),
    `schema_version = 1\nname = "Smoke docker"\nhost = "${host}"\nport = ${port}\nuser = "spelaion"\nauth = ["key"]\nidentity_file = '${key}'\n`,
  );
  await page.waitFor("the Docker host in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke docker'))`);
  await page.open("Smoke docker");
  await page.waitForDialog("Trust this server's key?");
  await page.clickButton("Trust and connect");
  await page.waitForStatus("Connected");
  // Ctrl+Shift+K: the host's containers beside the pane.
  await driver.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'K', ctrlKey: true, shiftKey: true, bubbles: true }))`);
  await page.waitFor("the containers, with their state as text", `[...document.querySelectorAll('.containers-row')].some((r) => r.textContent.startsWith('app') && r.textContent.includes('Running'))`);
  await page.shot("17-containers-panel");
  await driver.evaluate(`document.querySelector('.tab-panel:not([hidden]) .containers-panel').dataset.smokePanel = 'first'`);
  const opened = await focusElsewhere(".tab-panel:not([hidden]) .containers-list");
  if (opened !== null) throw new Error(`the containers' list did not take the focus as the panel opened: ${opened} has it`);
  await searchOverTerminal(page, "with its host's containers beside it (SSH-407)", { meanwhile: () => page.shot("17a-search-bar-containers") });
  await driver.evaluate(`(document.querySelector('.tab-panel:not([hidden]) .containers-list').focus(), true)`);
  // The list has the focus: "app" is the first, Enter opens its shell beside.
  const list = await page.mark("the containers' list", `document.querySelector('.containers-list')`);
  await driver.pressEnter(list);
  await page.waitFor("the container's shell in a second pane", `document.querySelectorAll('.tab-panel:not([hidden]) .pane').length === 2 && ${terminalsThere(2)}`);
  // The split leaves the panel as it was, its containers still listed (SSH-290), and the new
  // shell has the focus. Taken back by the list, what was being typed into the shell went to
  // the list (SSH-260: "echo in" ran, the rest of the line lost).
  const kept = await driver.evaluate(`(() => { const p = document.querySelector('.tab-panel:not([hidden]) .containers-panel'); return { same: p?.dataset.smokePanel === 'first', rows: p?.querySelectorAll('.containers-row').length ?? 0 }; })()`);
  if (!kept.same || kept.rows === 0) throw new Error(`the split drew the containers panel anew: ${JSON.stringify(kept)}`);
  const elsewhere = await focusElsewhere(".tab-panel:not([hidden]) .pane[data-focused] .xterm-helper-textarea");
  if (elsewhere !== null) throw new Error(`the container's shell does not have the focus beside its host's containers: ${elsewhere} has it`);
  // What is typed before the container's shell prints its prompt is lost: wait for it.
  await page.waitFor("the container's prompt", `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane[data-focused] .xterm-rows > div')].some((r) => /[#$] *$/.test(r.textContent.trimEnd()))`);
  const input = await page.mark("the container pane's input", `document.querySelector('.tab-panel:not([hidden]) .pane[data-focused] .xterm-helper-textarea')`);
  await driver.typeInto(input, "echo in-container-$((6*7))");
  await driver.pressEnter(input);
  await page.waitFor("the container's answer", `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane[data-focused] .xterm-rows > div')].some((r) => r.textContent.trim() === 'in-container-42')`);
  await page.shot("18-container-shell");
  log("a container's shell opened from the panel, in a pane beside its host's");
  step = "a container's files from the panel, in a tab of their own (SSH-97)";
  // The "files" container's files (SSH-97), in a tab of their own: listed through the host's
  // engine, a folder opened.
  const filesRow = await page.mark("the files container's row", `[...document.querySelectorAll('.containers-row')].find((r) => r.querySelector('.containers-name')?.textContent === 'files')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(filesRow)}).click(), true)`);
  const inTab = await page.mark("Open in: a tab", `[...document.querySelectorAll('.containers-open-in [role=radio]')].find((b) => b.textContent.trim() === 'a tab')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(inTab)}).click(), true)`);
  const filesButton = await page.mark("the Files button", `[...document.querySelectorAll('.containers-actions button')].find((b) => !b.disabled && b.textContent.trim() === 'Files')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(filesButton)}).click(), true)`);
  await page.waitFor("the container's files in a tab", `[...document.querySelectorAll('.tab-panel:not([hidden]) .files-status')].some((s) => s.textContent.includes('in the container files')) && [...document.querySelectorAll('.tab-panel:not([hidden]) .files-name')].some((n) => n.textContent === 'data')`);
  // By name from the last: hello.txt is drawn first however many files other runs left there
  // under from-here-…, since a list draws only the rows in sight (SSH-381).
  const byName = await page.mark("the files' Name header", `document.querySelector('.tab-panel:not([hidden]) .files-remote .files-header-cell')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(byName)}).click(), true)`);
  await page.waitFor("the files by name from the last", `document.querySelector(${JSON.stringify(byName)}).getAttribute('aria-sort') === 'descending'`);
  const dataRow = await page.mark("the data folder", `[...document.querySelectorAll('.tab-panel:not([hidden]) .files-row')].find((r) => r.querySelector('.files-name')?.textContent === 'data')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(dataRow)}).dispatchEvent(new MouseEvent("dblclick", { bubbles: true })), true)`);
  await page.waitFor("the container's /data", `[...document.querySelectorAll('.tab-panel:not([hidden]) .files-name')].some((n) => n.textContent === 'hello.txt')`);
  await page.shot("18a-container-files");
  log("a container's files listed from the panel, in a tab of their own");
  step = "this machine's files beside the container's, and a file dragged each way (SSH-54)";
  // A folder of the smoke test's own, with a file to upload under a name no run used before.
  const localDir = join(dirs.top, "local");
  mkdirSync(localDir, { recursive: true });
  const upName = `from-here-${Date.now()}.txt`;
  writeFileSync(join(localDir, upName), "uploaded\n");
  const panel = ".tab-panel:not([hidden])";
  const localToggle = await page.mark("the local pane's button", `document.querySelector('${panel} .files-local-toggle')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(localToggle)}).click(), true)`);
  await page.waitFor("the local pane", `(document.querySelector('${panel} .files-local .files-path')?.value ?? '') !== ''`);
  await driver.evaluate(`(() => { const e = document.querySelector('${panel} .files-local .files-path');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(localDir)});
    e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await driver.evaluate(`(document.querySelector('${panel} .files-local .files-bar').requestSubmit(), true)`);
  await page.waitFor("the local folder listed", `[...document.querySelectorAll('${panel} .files-local .files-name')].some((n) => n.textContent === ${JSON.stringify(upName)})`);
  // A drag is the pointer's own: pressed on a row, moved onto the other side's list, let go.
  const drag = (from, to) =>
    driver.evaluate(`(() => { const row = document.querySelector(${JSON.stringify(from)}); const list = document.querySelector(${JSON.stringify(to)});
      const a = row.getBoundingClientRect(); const b = list.getBoundingClientRect();
      const x = b.left + b.width / 2; const y = b.bottom - 8;
      row.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: a.left + 20, clientY: a.top + a.height / 2 }));
      window.dispatchEvent(new PointerEvent('pointermove', { clientX: x, clientY: y }));
      window.dispatchEvent(new PointerEvent('pointerup', { clientX: x, clientY: y }));
      return true; })()`);
  const localRow = await page.mark("the file to upload", `[...document.querySelectorAll('${panel} .files-local .files-row')].find((r) => r.querySelector('.files-name')?.textContent === ${JSON.stringify(upName)})`);
  await drag(localRow, `${panel} .files-remote .files-list`);
  await page.waitFor("the file uploaded into the container's /data", `[...document.querySelectorAll('${panel} .files-remote .files-name')].some((n) => n.textContent === ${JSON.stringify(upName)})`);
  const remoteRow = await page.mark("the container's hello.txt", `[...document.querySelectorAll('${panel} .files-remote .files-row')].find((r) => r.querySelector('.files-name')?.textContent === 'hello.txt')`);
  await drag(remoteRow, `${panel} .files-local .files-list`);
  await page.waitFor("hello.txt downloaded into the local folder", `[...document.querySelectorAll('${panel} .files-local .files-name')].some((n) => n.textContent === 'hello.txt')`);
  const downloaded = readFileSync(join(localDir, "hello.txt"), "utf8");
  if (downloaded !== "spelaion\n") throw new Error(`the downloaded hello.txt holds ${JSON.stringify(downloaded)}`);
  await page.shot("18b-local-pane");
  // The uploaded file goes: the container outlives this run, and may be shared with others.
  const uploaded = `[...document.querySelectorAll('${panel} .files-remote .files-row')].find((r) => r.querySelector('.files-name')?.textContent === ${JSON.stringify(upName)})`;
  await page.act("the uploaded file", uploaded, "(e) => e.click()");
  await page.waitFor("the uploaded file selected", `${uploaded}?.getAttribute('aria-selected') === 'true'`);
  await driver.evaluate(`(document.querySelector('${panel} .files-remote .files-list').dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true, cancelable: true })), true)`);
  await page.waitForDialog(upName);
  await page.clickButton("Delete");
  await page.waitFor("the uploaded file deleted", `!document.querySelector('dialog[open]') && !${uploaded}`);
  log("a file uploaded by dragging it from the local pane, and one downloaded by dragging it there; the uploaded one deleted");
  await page.closeTab("files");
  // The tab shows its focused pane, the container's: closing it closes both panes, asking first.
  await page.closeTab("app", { asks: true });
}

/** Whether `program` is on this process's `PATH`, as the app looks for it (with `PATHEXT` on
 *  Windows): the app inherits this environment. */
function onPath(program) {
  const extensions = windows ? (process.env.PATHEXT ?? ".COM;.EXE").split(";").filter((ext) => ext !== "") : [""];
  return (process.env.PATH ?? "")
    .split(windows ? ";" : ":")
    .filter((dir) => dir !== "")
    .some((dir) => extensions.some((ext) => existsSync(join(dir, `${program}${ext}`))));
}

/** The container of this machine whose shell the smoke test opens: SMOKE_LOCAL_CONTAINER, else
 *  testing/docker's target when it runs here; `null` for none. */
function localContainer(engine) {
  if (process.env.SMOKE_LOCAL_CONTAINER) return process.env.SMOKE_LOCAL_CONTAINER;
  const project = process.env.SMOKE_COMPOSE_PROJECT ?? "spelaionssh-testing";
  try {
    const names = execFileSync(
      engine,
      ["ps", "--filter", `label=com.docker.compose.project=${project}`, "--filter", "label=com.docker.compose.service=target", "--format", "{{.Names}}"],
      { encoding: "utf8", timeout: 30_000, stdio: ["ignore", "pipe", "ignore"], windowsHide: true },
    );
    return names.split(/\r?\n/).find((name) => name.trim() !== "")?.trim() ?? null;
  } catch {
    return null;
  }
}

/** SSH-183: this machine's own containers. Where Docker or Podman is on the PATH, the activity
 *  bar has their view, and a container's shell opens from it in a tab of its own (testing/
 *  docker's target, or SMOKE_LOCAL_CONTAINER; without one running it says it was skipped).
 *  Where neither is, neither the activity bar nor the palette offers anything of them. */
async function localContainers(page) {
  const engine = ["docker", "podman"].find(onPath);
  const button = `document.querySelector('.activity-button[aria-controls="containers-panel"]')`;
  // The palette offers them only where there is an engine, as the activity bar does.
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  const item = `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith("Show or hide this machine's containers"))`;
  const offered = await driver.evaluate(`!!${item}`);
  if (offered !== Boolean(engine)) throw new Error(`the palette ${offered ? "offers" : "does not offer"} this machine's containers, with ${engine ?? "no engine"} here`);
  if (!engine) {
    await driver.evaluate(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
    await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);
    // The page asked for the engine when it started, long before this step.
    if (await driver.evaluate(`!!${button}`)) throw new Error("the activity bar offers this machine's containers where it has no engine");
    log("no docker or podman here: nothing of this machine's containers is offered");
    return;
  }
  // The palette's command shows the view; the activity bar has its button.
  const command = await page.mark("the palette's Show or hide this machine's containers", item);
  // SSH-284: Docker on a GitHub Windows runner took 21 s and more over its first listing in
  // this job (2 to 5 s on an idle runner), the smoke test's own as slow as the app's. Asked
  // first here, so the panel lists what the engine has; an engine that does not answer the
  // app within its limit is the panel's to explain.
  const warming = Date.now();
  const warmed = await new Promise((done) =>
    execFile(engine, ["ps", "--all"], { timeout: 60_000, windowsHide: true }, (error) =>
      done(`${error ? `failed (${error.killed ? "stopped at 60 s" : error.message.split("\n")[0]})` : "answered"} in ${Date.now() - warming} ms`),
    ),
  );
  log(`this machine's \`${engine} ps\`, asked by the smoke test before the panel, ${warmed}`);
  const asked = Date.now();
  await driver.evaluate(`document.querySelector(${JSON.stringify(command)}).click()`);
  const opener = await page.mark("the button of this machine's containers, pressed", `(() => { const b = ${button}; return b?.getAttribute('aria-pressed') === 'true' ? b : null; })()`);
  try {
    await page.waitFor(
      "this machine's containers, or why there are none",
      `!!document.querySelector('#containers-panel .containers-list, #containers-panel .containers-note:not(:first-child)') && !document.querySelector('#containers-panel')?.innerText.includes('Asking this machine')`,
    );
  } finally {
    log(`the panel waited ${Date.now() - asked} ms for its listing`);
  }
  await page.shot("19-local-containers");
  // An engine that gave no list says why: one that does not answer in time is stopped.
  const trouble = await driver.evaluate(`document.querySelector('#containers-panel .containers-trouble')?.innerText ?? null`);
  if (trouble !== null) log(`this machine's ${engine} gave no list: ${trouble}`);
  const name = localContainer(engine);
  if (name === null) {
    log(`SKIPPED: ${engine} is here but runs no testing/docker target (SMOKE_LOCAL_CONTAINER)`);
  } else {
    const row = await page.mark(
      `the container ${name}, running`,
      `[...document.querySelectorAll('#containers-panel .containers-row')].find((r) => r.querySelector('.containers-name')?.textContent === ${JSON.stringify(name)} && r.textContent.includes('Running'))`,
    );
    await driver.evaluate(`document.querySelector(${JSON.stringify(row)}).click()`);
    const shell = await page.mark("the panel's Shell", `[...document.querySelectorAll('#containers-panel button')].find((b) => !b.disabled && b.textContent.trim() === 'Shell')`);
    await driver.evaluate(`document.querySelector(${JSON.stringify(shell)}).click()`);
    await page.waitFor(
      "a tab of the container's shell, in front",
      `document.querySelector('[role=tab][aria-selected=true]')?.textContent.includes(${JSON.stringify(name)}) && !!document.querySelector('.tab-panel:not([hidden]) .terminal-host')`,
    );
    // What is typed before the container's shell prints its prompt is lost: wait for it.
    await page.waitFor("the local container's prompt", `[...document.querySelectorAll('.tab-panel:not([hidden]) .pane[data-focused] .xterm-rows > div, .tab-panel:not([hidden]) .xterm-rows > div')].some((r) => /[#$] *$/.test(r.textContent.trimEnd()))`);
    const input = await page.mark("the local container's input", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
    // The first characters can still be lost after the prompt (a container just started, seen
    // with full-smoke.ps1's fresh one): typed again every 3 s until it answers, as a local shell is.
    const answered = `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => r.textContent.trim() === 'on-this-machine-42')`;
    let attempt = 0;
    for (;;) {
      attempt += 1;
      await driver.typeInto(input, "echo on-this-machine-$((6*7))");
      await driver.pressEnter(input);
      try {
        await page.waitFor("the local container's answer", answered, 3_000);
        break;
      } catch (error) {
        if (attempt === 10) throw error;
      }
    }
    await page.shot("20-local-container-shell");
    log(`a shell of this machine's container ${name} opened from the side panel, in a tab of its own`);
    await page.closeTab(name, { asks: true });
  }
  // Pressed again, the view hides.
  await driver.evaluate(`document.querySelector(${JSON.stringify(opener)}).click()`);
  await page.waitFor("this machine's containers hidden", `!document.querySelector('#containers-panel')`);
  // The connections again, as the steps after this one expect.
  await page.clickButton("Connections", { label: true });
  await page.waitFor("the connections", `!!document.querySelector('#connections-panel')`);
}

/** SSH-100: a whole workload in panes. From the Kubernetes tree beside a host that has kubectl
 *  (SSH-262), a double click on one of testing/docker's three trio pods opens its shell, its menu
 *  opens its files (SSH-105), and its "Open all pods of trio" opens each pod's shell in a pane
 *  of one tab, every pane marked as a member of one input group of three, and one line typed in
 *  one pane reaches all three pods. Against kubehost (SMOKE_KUBE, 127.0.0.1:24261 by default,
 *  with testing/docker's `--profile kube`); where none answers it says it was skipped. */
async function workloadPanes(page) {
  const [host, port] = (process.env.SMOKE_KUBE ?? "127.0.0.1:24261").split(":");
  if (!(await listening(host, port))) {
    log(`SKIPPED: no host with kubectl answers at ${host}:${port} (SMOKE_KUBE, testing/docker's --profile kube)`);
    return;
  }
  const key = join(keys, "id_ed25519");
  writeFileSync(
    join(dirs.personal, "servers", "kube.toml"),
    `schema_version = 1
name = "Smoke kube"
host = "${host}"
port = ${port}
user = "spelaion"
auth = ["key"]
identity_file = '${key}'
`,
  );
  await page.waitFor("the Kubernetes host in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke kube'))`);
  await page.open("Smoke kube");
  await page.waitForDialog("Trust this server's key?");
  await page.clickButton("Trust and connect");
  await page.waitForStatus("Connected");
  // The palette's command shows the host's Kubernetes beside the pane.
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  const command = await page.mark(
    "the palette's Show or hide the server's Kubernetes",
    `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith("Show or hide the server's Kubernetes"))`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(command)}).click()`);
  // SSH-262: the tree, its context and namespace expanded with a click.
  const panel = ".pods-panel";
  await expandKube(page, panel, 1, "test");
  await expandKube(page, panel, 2, "spelaion-panes");
  await page.waitFor(
    "trio's three pods, running, each of the deployment trio",
    `${kubePods(panel, "trio-")}.filter((r) => r.textContent.includes('Running') && r.textContent.includes('Deployment trio')).length === 3`,
  );
  await page.shot("21-pods-panel");
  const firstPod = await driver.evaluate(`${kubePods(panel, "trio-")}[0].querySelector('.connection-name').textContent`);
  const podRow = kubeRow(panel, 3, firstPod);
  const inTab = await page.mark("Open in: a tab", `[...document.querySelectorAll('.pods-panel .containers-open-in [role=radio]')].find((b) => b.textContent.trim() === 'a tab')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(inTab)}).click(), true)`);
  // A double click on a pod opens its shell (bash, otherwise sh).
  await driver.evaluate(`(${podRow}.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), true)`);
  await page.waitFor(
    `a tab of ${firstPod}'s shell, in front`,
    `document.querySelector('[role=tab][aria-selected=true]')?.textContent.includes(${JSON.stringify(firstPod)}) && !!document.querySelector('.tab-panel:not([hidden]) .terminal-host')`,
  );
  await page.waitFor("the pod's prompt", `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => /[#$] *$/.test(r.textContent.trimEnd()))`);
  log(`a double click on ${firstPod} opened its shell`);
  await page.closeTab(firstPod, { asks: true });
  // SSH-105, from the pod's menu: its files, in a tab of their own, through the host's kubectl.
  const openMenu = () =>
    driver.evaluate(
      `(() => { const e = ${podRow}; const b = e.getBoundingClientRect();
                e.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 10, clientY: b.top + 5 })); return true; })()`,
    );
  await openMenu();
  const items = await page.waitFor("the pod's menu", `[...document.querySelectorAll('.menu [role=menuitem]')].map((e) => e.textContent.trim()).join(' | ')`);
  if (items !== "Shell | View logs | Files | Open all pods of trio") throw new Error(`the pod's menu holds ${items}`);
  await chooseInMenu(page, "Files");
  await page.waitFor(
    "the pod's files listed in a tab, nothing turned off",
    `[...document.querySelectorAll('.tab-panel:not([hidden]) .files-status')].some((s) => s.textContent.includes(${JSON.stringify(firstPod)})) &&
     document.querySelectorAll('.tab-panel:not([hidden]) .files-remote .files-row').length > 0 &&
     ![...document.querySelectorAll('.tab-panel:not([hidden]) .files-remote *')].some((e) => e.textContent.includes("image has no"))`,
  );
  await page.shot("21a-pod-files");
  log(`the files of pod ${firstPod} listed through the host's kubectl`);
  await page.closeTab(firstPod);
  await openMenu();
  await chooseInMenu(page, "Open all pods of trio");
  const panes = `document.querySelectorAll('.tab-panel:not([hidden]) .pane')`;
  await page.waitFor(
    "three panes in one tab, each marked as one of an input group of three",
    `${panes}.length === 3 && document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host').length === 3 &&
     [...${panes}].every((p) => /^Input group \\d+ · sessions: 3$/.test(p.querySelector('.group-mark')?.textContent ?? ''))`,
  );
  // What is typed before a pod's shell prints its prompt is lost there: wait for all three.
  await page.waitFor(
    "the three pods' prompts",
    `[...${panes}].every((p) => [...p.querySelectorAll('.xterm-rows > div')].some((r) => /[#$] *$/.test(r.textContent.trimEnd())))`,
  );
  const input = await page.mark("the focused pod pane's input", `document.querySelector('.tab-panel:not([hidden]) .pane[data-focused] .xterm-helper-textarea')`);
  await driver.typeInto(input, "echo together-$((6*7)) $HOSTNAME");
  await driver.pressEnter(input);
  const answers = await page.waitFor(
    "the line's answer in each of the three panes, from three different pods",
    `(() => { const names = [...${panes}].map((p) => [...p.querySelectorAll('.xterm-rows > div')].map((r) => r.textContent.trim()).find((t) => /^together-42 trio-/.test(t)));
              return names.every(Boolean) && new Set(names).size === 3 && names.join(' | '); })()`,
  );
  log(`one line typed in one pane reached the three pods: ${answers}`);
  await page.shot("22-workload-panes");
  // The tab shows its focused pane, the first pod's: closing it closes the three, asking first.
  const name = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true]')?.textContent.trim().match(/trio-[a-z0-9-]+/)?.[0] ?? ''`);
  if (!name) throw new Error("the workload's tab is not named after a pod");
  await page.closeTab(name, { asks: true });
  await page.closeTab("Smoke kube", { asks: true });
}

/** SSH-269: the connection editor's sections are tabs under its header. It opens on General; a
 *  field of another tab is reached by choosing that tab; ← → Home End move between the tabs, one
 *  tab stop; the dialog keeps its size and its footer whatever the tab; and a save with a wrong
 *  field in another tab shows that tab, the focus on the field. Nothing is saved. */
async function editorTabs(page) {
  const DIALOG = "document.querySelector('dialog[open]')";
  const chosen = `[...${DIALOG}.querySelectorAll('[role=tablist] [role=tab]')].find((t) => t.getAttribute('aria-selected') === 'true')?.textContent.trim()`;
  const panel = `${DIALOG}.querySelector('[role=tabpanel]')`;
  await page.clickButton("New connection…", { label: true });
  await page.waitFor("the connection editor", `!!${DIALOG}?.querySelector('[role=tablist]')`);
  const names = await driver.evaluate(`[...${DIALOG}.querySelectorAll('[role=tablist] [role=tab]')].map((t) => t.textContent.trim()).join(', ')`);
  if (names !== "General, Authentication, Route, Terminal, Session, Files, Forwards, Tools") throw new Error(`the editor's tabs are ${names}`);
  if ((await driver.evaluate(chosen)) !== "General") throw new Error(`the editor opens on ${await driver.evaluate(chosen)}, not General`);
  const linked = await driver.evaluate(
    `(() => { const t = ${DIALOG}.querySelector('[role=tab][aria-selected=true]'); const p = ${panel}; return t.getAttribute('aria-controls') === p.id && p.getAttribute('aria-labelledby') === t.id; })()`,
  );
  if (!linked) throw new Error("the chosen tab and its panel are not linked by aria-controls and aria-labelledby");
  const oneLine = await driver.evaluate(
    `(() => { const l = ${DIALOG}.querySelector('[role=tablist]'); const tops = new Set([...l.children].map((t) => Math.round(t.getBoundingClientRect().top))); return tops.size === 1 && l.scrollWidth <= l.clientWidth; })()`,
  );
  if (!oneLine) throw new Error("the editor's tabs do not fit on one line");
  // The size of the dialog and where its footer is, to compare once another tab shows.
  const frame = `(() => { const d = ${DIALOG}.getBoundingClientRect(); const f = ${DIALOG}.querySelector('.dialog-actions').getBoundingClientRect(); return [Math.round(d.width), Math.round(d.height), Math.round(f.top)].join('x'); })()`;
  const general = await driver.evaluate(frame);
  await page.fill("Host", "tabs.example.internal");

  // A field of a tab that is not General: only the chosen tab's fields show.
  await page.clickButton("Route");
  await page.waitFor("the Route tab chosen", `${chosen} === 'Route'`);
  if (await driver.evaluate(`!!${panel}.querySelector('input[id$="-host"]')`)) throw new Error("General's Host still shows in the Route tab");
  await page.fill("Connect timeout (seconds)", "0");
  // A new server's Route says nothing of its own: its tab says so at the top.
  const note = await driver.evaluate(`${panel}.firstElementChild?.textContent.trim()`);
  if (note !== "Inherited or default values") throw new Error(`the Route tab starts with "${note}", not the note of inherited values`);
  const route = await driver.evaluate(frame);
  if (route !== general) throw new Error(`the editor changed its size or footer with the tab: ${general} on General, ${route} on Route`);

  // The arrows, Home and End move between the tabs, choosing each; one tab stop.
  const press = async (key) => {
    const at = await page.mark("the focused tab", `document.activeElement?.getAttribute('role') === 'tab' ? document.activeElement : null`);
    await driver.pressKey(at, key);
    return driver.evaluate(`(() => { const e = document.activeElement; return e.getAttribute('aria-selected') === 'true' ? e.textContent.trim() : 'not chosen: ' + e.textContent.trim(); })()`);
  };
  await driver.evaluate(`(${DIALOG}.querySelector('[role=tab][aria-selected=true]').focus(), true)`);
  for (const [key, expected] of [
    ["ArrowRight", "Terminal"],
    ["ArrowLeft", "Route"],
    ["End", "Tools"],
    ["ArrowRight", "General"],
    ["ArrowLeft", "Tools"],
    ["Home", "General"],
  ]) {
    const now = await press(key);
    if (now !== expected) throw new Error(`${key} in the editor's tabs gave ${now}, not ${expected}`);
  }
  const stops = await driver.evaluate(`[...${DIALOG}.querySelectorAll('[role=tablist] [role=tab]')].filter((t) => t.tabIndex === 0).length`);
  if (stops !== 1) throw new Error(`the editor's tabs have ${stops} tab stops, not one`);
  // Tab leaves the strip for the chosen tab's first field.
  await driver.pressKey(await page.mark("the focused tab", `document.activeElement?.getAttribute('role') === 'tab' ? document.activeElement : null`), "Tab");
  const next = await driver.evaluate(`(() => { const e = document.activeElement; return e.closest('[role=tabpanel]') ? 'panel' : e.getAttribute('role') ?? e.tagName; })()`);
  if (next !== "panel") throw new Error(`Tab from the editor's tabs went to ${next}, not the tab's first field`);
  await page.shot("02b-editor-tabs");
  await page.accessible("the connection editor's tabs");

  // Saved from General with a wrong field in Route: Route shows, the focus on the field.
  await page.clickButton("Add connection");
  await page.waitFor("the Route tab chosen by the save's problem", `${chosen} === 'Route'`);
  await page.waitFor(
    "the focus on the connect timeout, its problem said",
    `document.activeElement?.closest('[role=tabpanel]') && document.activeElement.value === '0' && ${panel}.innerText.includes('Connect timeout') && !!${panel}.querySelector('.field-error')`,
  );
  await page.shot("02c-editor-problem-tab");
  await page.clickButton("Cancel");
  await page.waitFor("the editor closed", `!${DIALOG}`);
  log("the connection editor's sections are tabs: one tab stop, its size kept, a save problem shows its tab");
}

/** SSH-210: the activity bar is a toolbar and Settings' categories a tablist, each one tab stop:
 *  ↑ ↓ Home End move within it, as a person presses them, and Tab leaves it in one step for the
 *  side panel, or for the category's first field. */
async function oneTabStop(page) {
  /** Presses `key` where the focus is, and returns what then has it: `probe` of the focused element. */
  const press = async (key, probe, options = {}) => {
    const at = await page.mark("the focused element", "document.activeElement !== document.body ? document.activeElement : null");
    await driver.pressKey(at, key, options);
    return driver.evaluate(`(() => { const e = document.activeElement; return ${probe}; })()`);
  };
  const item = "e.dataset.item ?? null";
  const first = await page.mark("the activity bar's Connections button", `document.querySelector('.activity-bar [data-item="connections"]')`);
  await driver.evaluate(`(document.querySelector(${JSON.stringify(first)}).focus(), true)`);
  const stops = await driver.evaluate(`[...document.querySelectorAll('.activity-bar button')].filter((b) => b.tabIndex === 0).length`);
  if (stops !== 1) throw new Error(`the activity bar has ${stops} tab stops, not one`);
  const moves = [
    ["ArrowDown", "transfers"],
    ["ArrowUp", "connections"],
    ["End", "settings"],
    ["ArrowUp", "agents"],
    ["ArrowDown", "settings"],
    ["ArrowDown", "connections"],
    ["Home", "connections"],
  ];
  for (const [key, expected] of moves) {
    const now = await press(key, item);
    if (now !== expected) throw new Error(`${key} in the activity bar went to ${now}, not ${expected}`);
  }
  const after = await press("Tab", `e.closest('.activity-bar') ? 'activity bar' : e.closest('#connections-panel') ? 'side panel' : e.className`);
  if (after !== "side panel") throw new Error(`Tab from the activity bar went to ${after}, not the side panel`);
  const back = await press("Tab", item, { shift: true });
  if (back !== "connections") throw new Error(`Shift+Tab from the side panel went to ${back}, not the activity bar's Connections`);
  log("the activity bar is one tab stop: the arrows move in it, Tab leaves it for the side panel");

  await page.clickButton("Settings", { label: true });
  await page.waitFor("Settings' categories, the chosen one focused", `document.activeElement?.getAttribute('role') === 'tab' && document.activeElement.getAttribute('aria-selected') === 'true'`);
  const tabs = await driver.evaluate(`[...document.querySelectorAll('dialog[open] [role=tablist] [role=tab]')].filter((b) => b.tabIndex === 0).length`);
  if (tabs !== 1) throw new Error(`Settings' categories have ${tabs} tab stops, not one`);
  const chosen = `e.getAttribute('aria-selected') === 'true' ? e.textContent.trim() + ' / ' + document.querySelector('dialog[open] [role=tabpanel] h3').textContent.trim() : 'not chosen: ' + e.textContent.trim()`;
  // Settings opens on the category chosen last: Home starts from the first.
  const categories = [
    ["Home", "Appearance / Appearance"],
    ["ArrowDown", "Terminal / Terminal"],
    ["ArrowUp", "Appearance / Appearance"],
    ["End", "Updates / Updates"],
    ["Home", "Appearance / Appearance"],
  ];
  for (const [key, expected] of categories) {
    const now = await press(key, chosen);
    if (now !== expected) throw new Error(`${key} in Settings' categories gave ${now}, not ${expected}`);
  }
  const field = await press("Tab", `e.closest('[role=tabpanel]') ? 'panel' : e.getAttribute('role') ?? e.tagName`);
  if (field !== "panel") throw new Error(`Tab from Settings' categories went to ${field}, not the category's first field`);
  await page.clickButton("Close settings", { label: true });
  await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
  log("Settings' categories are one tab stop: the arrows choose one, Tab goes to its first field");
}

/** SSH-209: from a focused terminal, Ctrl+F6 reaches every region of the window in order and
 *  comes back to the same terminal, and Ctrl+Shift+F6 goes the other way. The keys are pressed
 *  as a person presses them, so the terminal has to let them through. */
async function regionKeys(page) {
  const region = `(() => { const e = document.activeElement;
    return e.closest('.title-bar') ? 'title bar' : e.closest('.activity-bar') ? 'activity bar' : e.closest('aside.sidebar') ? 'side panel'
      : e.closest('.tab-strip') ? 'tab strip' : e.closest('.xterm') ? 'terminal' : e.closest('.files') ? 'files'
      : e.closest('.containers-panel') ? 'containers' : 'elsewhere: ' + e.tagName + '.' + e.className; })()`;
  const terminal = await page.mark("the session's terminal", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
  // Kept apart: marking the focused element below moves the mark off it.
  await driver.evaluate(`(window.smokeTerminal = document.querySelector(${JSON.stringify(terminal)}), window.smokeTerminal.focus(), true)`);
  const press = async (shift) => {
    const at = await page.mark("the focused element", "document.activeElement !== document.body ? document.activeElement : null");
    await driver.pressKey(at, "F6", { ctrl: true, shift });
    return driver.evaluate(region);
  };
  const forward = [];
  for (let i = 0; i < 9; i++) {
    const now = await press(false);
    forward.push(now);
    if (now === "terminal") break;
  }
  if (forward.at(-1) !== "terminal") throw new Error(`Ctrl+F6 from the terminal did not come back to it: ${forward.join(" → ")}`);
  for (const expected of ["title bar", "activity bar", "side panel", "tab strip"]) {
    if (!forward.includes(expected)) throw new Error(`Ctrl+F6 did not reach the ${expected}: ${forward.join(" → ")}`);
  }
  const same = await driver.evaluate(`document.activeElement === window.smokeTerminal`);
  if (!same) throw new Error("Ctrl+F6 came back to another element than the terminal it left");
  const backward = [];
  for (let i = 0; i < forward.length; i++) backward.push(await press(true));
  const expected = [...forward.slice(0, -1).reverse(), "terminal"];
  if (backward.join() !== expected.join()) throw new Error(`Ctrl+Shift+F6 went ${backward.join(" → ")}, not ${expected.join(" → ")}`);
  log(`Ctrl+F6 from the terminal: ${forward.join(" → ")}; Ctrl+Shift+F6 the other way`);
}

/** Whether the team folder's group in the tree says `text`, as a page expression. */
function groupSays(text) {
  return `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('smoke-team') && e.textContent.includes(${JSON.stringify(text)}))`;
}

/** Opens the context menu of the tree's row named `name`. */
async function menuOn(page, name) {
  await page.openMenu(
    `the row "${name}"`,
    `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith(${JSON.stringify(name)}))`,
  );
}

/** Waits for the tree to show the personal `kind` (server or folder) at `path`, and no row of it at
 *  `before`: a move's dialog closes before the tree is read again, and until then the row is the one
 *  of the old path, whose menu acts on nothing (SSH-348). */
function movedInTree(page, kind, before, path) {
  return page.waitFor(`the ${kind} ${before} at ${path} in the tree`, `!!${rowAt(kind, path)} && !${rowAt(kind, before)}`);
}

/** The tree's row of the personal `kind` (server or folder) at `path`, as an expression. */
function rowAt(kind, path) {
  return `document.getElementById(${JSON.stringify(`tree-${encodeURIComponent(`${kind}:${kind === "server" ? "\u0000" : ""}${path}`)}`)})`;
}

/** The tree's folder row named exactly `name`, as a page expression. */
function folderRow(name) {
  return `[...document.querySelectorAll('.connection-tree .tree-folder')].find((e) => e.querySelector('.connection-name')?.textContent === ${JSON.stringify(name)})`;
}

/** SSH-304 (CONN-6): a folder made from New connection's arrow and one inside it from its menu, a
 *  name that would leave the connections refused, its defaults saved in `_folder.toml`; renamed
 *  with F2 and what agents may do following its server; copied with no agent access, moved, and
 *  deleted after saying how many servers and folders go with it. In between, one server alone
 *  (SSH-314): see `oneServer`. */
async function treeFolders(page) {
  const servers = join(dirs.personal, "servers");
  const closed = () => page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  const shown = (name) => page.waitFor(`the folder ${name} in the tree, selected`, `${folderRow(name)}?.getAttribute('aria-selected') === 'true'`);
  const inMenu = async (name, item) => {
    await page.openMenu(`the folder ${name}`, folderRow(name));
    await chooseInMenu(page, item);
  };

  await page.clickButton("More ways to add a connection", { label: true });
  await chooseInMenu(page, "New folder…");
  await page.waitForDialog("New folder");
  await page.fill("Name", "../smoke-out");
  await page.clickButton("Create folder");
  await page.waitForDialog("cannot be a folder's name");
  if (existsSync(join(dirs.personal, "smoke-out"))) throw new Error("a folder's name reached outside the connections");
  await page.fill("Name", "smoke-lab");
  await page.clickButton("Create folder");
  await closed();
  await shown("smoke-lab");
  await inMenu("smoke-lab", "New folder…");
  await page.waitForDialog("New folder in smoke-lab");
  await page.fill("Name", "deep");
  await page.clickButton("Create folder");
  await closed();
  await shown("deep");
  if (!existsSync(join(servers, "smoke-lab", "deep", "_folder.toml"))) throw new Error("the folder inside was not written");

  // Its defaults, with the connection editor's fields but those only a server has.
  await inMenu("smoke-lab", "Edit defaults…");
  const editor = await page.waitForDialog("Defaults of smoke-lab");
  if (/\bHost\b/.test(editor) || editor.includes("Test connection")) throw new Error(`a folder's defaults offer what only a server has: ${editor}`);
  await page.shot("55-folder-defaults");
  await page.accessible("a folder's defaults");
  await page.clickButton("Authentication");
  await page.fill("User", "smoke-user");
  await page.clickButton("Save defaults");
  await closed();
  const defaults = readFileSync(join(servers, "smoke-lab", "_folder.toml"), "utf8");
  if (!/^user = "smoke-user"/m.test(defaults)) throw new Error(`the folder's defaults were not saved: ${defaults}`);

  // A server in it, which agents may run commands on.
  writeFileSync(join(servers, "smoke-lab", "deep", "inside.toml"), 'schema_version = 1\nhost = "inside.example.test"\n');
  const agentsFile = join(dirs.personal, "ssh", "agents.toml");
  const agents = existsSync(agentsFile) ? readFileSync(agentsFile, "utf8") : "schema_version = 1\n";
  writeFileSync(agentsFile, `${agents.trimEnd()}\n\n[[access]]\nserver = "smoke-lab/deep/inside"\nrun_commands = true\n`);
  const server = `[...document.querySelectorAll('.connection-tree [role=treeitem]')].find((e) => e.querySelector('.connection-name')?.textContent.startsWith('inside'))`;
  const deep = await page.mark("the folder deep", folderRow("deep"));
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(deep)}); if (e.getAttribute('aria-expanded') !== 'true') e.click(); return true; })()`);
  await page.waitFor("the server in the tree", `!!(${server})`, 10_000);

  // F2 renames.
  const row = await page.mark("the folder smoke-lab", folderRow("smoke-lab"));
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(row)}); e.click(); return true; })()`);
  await page.waitFor("smoke-lab closed by the click", `${folderRow("smoke-lab")}?.getAttribute('aria-expanded') === 'false'`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(row)}).click()`);
  await page.waitFor("smoke-lab open again", `${folderRow("smoke-lab")}?.getAttribute('aria-expanded') === 'true'`);
  await shown("smoke-lab");
  await driver.evaluate(`document.querySelector('.connection-tree').focus()`);
  await driver.evaluate(`document.querySelector('.connection-tree').dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true, cancelable: true }))`);
  await page.waitForDialog("Rename smoke-lab");
  await page.fill("Name", "smoke-live");
  await page.clickButton("Rename folder");
  await closed();
  await shown("smoke-live");
  if (existsSync(join(servers, "smoke-lab")) || !existsSync(join(servers, "smoke-live", "deep", "inside.toml"))) throw new Error("the folder was not renamed");
  await page.waitFor("the renamed folder still open, with its server", `!!(${server})`, 10_000);
  const renamedAgents = readFileSync(agentsFile, "utf8");
  if (renamedAgents.includes("smoke-lab/") || !renamedAgents.includes('server = "smoke-live/deep/inside"')) throw new Error(`agent access did not follow the folder: ${renamedAgents}`);

  await oneServer(page, agentsFile);

  // A copy, with no agent access; moved into the first, then the whole deleted.
  await inMenu("smoke-live", "Duplicate");
  await shown("smoke-live (copy)");
  if (!existsSync(join(servers, "smoke-live (copy)", "deep", "inside.toml"))) throw new Error("the folder was not copied");
  if (readFileSync(agentsFile, "utf8").includes("(copy)")) throw new Error("agents were given access to a copy");
  await inMenu("smoke-live (copy)", "Move to…");
  await page.waitForDialog("Move smoke-live (copy)");
  await page.select("Folder", "\u0000smoke-live");
  await page.clickButton("Move folder");
  await closed();
  await movedInTree(page, "folder", "smoke-live (copy)", "smoke-live/smoke-live (copy)");
  await shown("smoke-live (copy)");
  if (!existsSync(join(servers, "smoke-live", "smoke-live (copy)", "deep", "inside.toml"))) throw new Error("the folder was not moved");
  await page.shot("56-folder-moved");
  await inMenu("smoke-live", "Delete…");
  await page.waitForDialog("Servers: 2. Folders inside it: 3.");
  await page.shot("57-folder-delete");
  await page.accessible("the question before deleting a folder");
  await page.clickButton("Delete folder");
  await closed();
  await page.waitFor("the folder gone from the tree", `!(${folderRow("smoke-live")})`);
  if (existsSync(join(servers, "smoke-live"))) throw new Error("the folder's files are still there");
  if (readFileSync(agentsFile, "utf8").includes("smoke-live/")) throw new Error("agent access was left at a deleted server's path");
}

/** SSH-372: what was just moved, renamed or saved stays selected in the tree, whichever way the
 *  answers of the core and the focus come, and a row the person selects meanwhile stays too. The
 *  orders are forced, by holding the answers in the page:
 *  - "as the dialog goes": the change's own file change is read while its dialog is still open, and
 *    the panel's read is answered as the dialog leaves the page, before it gives the focus back;
 *  - "late": no read of the tree is answered until the step says so, the focus long back. */
async function keepsSelected(page) {
  const servers = join(dirs.personal, "servers");
  const text = 'schema_version = 1\nhost = "kept.example.test"\n';
  const files = ["kept-into/first.toml", "kept-folder/deep/inside.toml", "kept-server.toml"];
  const closed = () => page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  const row = (name) => `[...document.querySelectorAll('.connection-tree [role=treeitem]')].find((e) => e.querySelector('.connection-name')?.textContent === ${JSON.stringify(name)})`;
  const selected = (name) =>
    page.waitFor(
      `${name}, and only it, selected in the tree, with the focus there`,
      `(() => { const on = [...document.querySelectorAll('.connection-tree [aria-selected=true]')]; return on.length === 1 && on[0] === (${row(name)}) && document.activeElement === document.querySelector('.connection-tree'); })()`,
      5_000,
    );
  const hold = (change, order, before = "null") =>
    driver.evaluate(`(() => {
      const real = window.fetch; const held = { order: ${JSON.stringify(order)}, changed: false, last: null, go: null, done: false, end: () => { window.fetch = real; } };
      const until = new Promise((ok) => { held.go = ok; }); window.__heldReads = held;
      const read = async (url, init) => { const r = await real(url, init); return { headers: r.headers, body: await r.text() }; };
      const answer = ({ headers, body }) => ({ headers, json: async () => JSON.parse(body), text: async () => body });
      const dialogGone = () => new Promise((ok) => { const seen = new MutationObserver(() => { if (!document.querySelector('dialog[open]')) { seen.disconnect(); ok(); } }); seen.observe(document.body, { childList: true, subtree: true }); });
      window.fetch = async (url, init) => {
        const name = decodeURIComponent(String(url).split('/').pop());
        if (name === ${JSON.stringify(change)}) {
          if (held.order === 'late') { held.changed = true; return real(url, init); }
          const got = await read(url, init);
          while (${before}) await new Promise((ok) => setTimeout(ok, 10));
          held.changed = true;
          return answer(got);
        }
        if (name !== 'list_connections') return real(url, init);
        if (held.order === 'late') { if (held.changed) { held.done = true; await until; } return real(url, init); }
        if (held.changed && !held.done) { held.done = true; await dialogGone(); return answer(held.last); }
        held.last = await read(url, init);
        return answer(held.last);
      };
      return true;
    })()`);
  const end = async () => {
    const done = await driver.evaluate(`(() => { const held = window.__heldReads; held?.go(); held?.end(); delete window.__heldReads; return held?.done; })()`);
    if (!done) throw new Error("no read of the tree was held: the order was not forced");
  };
  const inTree = async (name) => {
    await driver.evaluate(`(document.querySelector('.connection-tree').focus(), true)`);
    await page.openMenu(name, row(name));
  };
  /** Opens the dialog of `item` on the row `name` with `fill`, and confirms it with the reads in
   *  the first order: `now` is what must be selected after it. */
  const change = async ({ name, item, title, fill, command, kind, path, button, now }) => {
    await inTree(name);
    await chooseInMenu(page, item);
    await page.waitForDialog(title);
    await fill();
    await hold(command, "as the dialog goes", `!!${rowAt(kind, path)}`);
    await page.clickButton(button);
    await closed();
    await selected(now);
    await end();
    log(`${button}: ${now} stays selected`);
  };
  try {
    for (const file of files) {
      mkdirSync(dirname(join(servers, file)), { recursive: true });
      writeFileSync(join(servers, file), text);
    }
    await page.waitFor("the step's rows in the tree", `!!(${row("kept-folder")}) && !!(${row("kept-into")}) && !!(${row("kept-server")})`);

    await change({
      name: "kept-folder",
      item: "Rename…",
      title: "Rename kept-folder",
      fill: () => page.fill("Name", "kept-renamed"),
      command: "rename_folder",
      kind: "folder",
      path: "kept-folder",
      button: "Rename folder",
      now: "kept-renamed",
    });
    const into = () => page.select("Folder", "\u0000kept-into");
    await change({ name: "kept-renamed", item: "Move to…", title: "Move kept-renamed", fill: into, command: "move_folder", kind: "folder", path: "kept-renamed", button: "Move folder", now: "kept-renamed" });
    await change({ name: "kept-server", item: "Move to…", title: "Move kept-server", fill: into, command: "move_connection", kind: "server", path: "kept-server", button: "Move connection", now: "kept-server" });

    // A new cluster entry, whose row the tree has only once it is read, long after the focus came back.
    await driver.evaluate(`(document.querySelector('.connection-tree').focus(), true)`);
    await page.clickButton("More ways to add a connection", { label: true });
    await chooseInMenu(page, "New cluster…");
    await page.waitForDialog("New cluster");
    await page.fill("Name", "kept-cluster");
    await page.fill("Context", "c");
    await page.fill("Namespace", "shop");
    await hold("add_cluster", "late");
    await page.clickButton("Save cluster");
    await closed();
    await page.waitFor("the focus back in the tree", `document.activeElement === document.querySelector('.connection-tree')`);
    await end();
    await selected("kept-cluster");

    // The person selects another row before the tree is read: it is theirs.
    await inTree("kept-server");
    await chooseInMenu(page, "Move to…");
    await page.waitForDialog("Move kept-server");
    await page.select("Folder", "\u0000");
    await hold("move_connection", "late");
    await page.clickButton("Move connection");
    await closed();
    await driver.evaluate(`((${row("kept-into")}).click(), true)`);
    await selected("kept-into");
    await end();
    await page.waitFor("the server at the top of the tree", `!!${rowAt("server", "kept-server")}`);
    await selected("kept-into");
    log("a cluster stays selected as the tree is read late, and what the person selects meanwhile is kept");
  } finally {
    await driver.evaluate(`(window.__heldReads?.go(), window.__heldReads?.end(), true)`).catch(() => {});
    for (const file of ["kept-into", "kept-folder", "kept-renamed", "kept-server.toml"]) rmSync(join(servers, file), { recursive: true, force: true });
    rmSync(join(dirs.personal, "clusters", "kept-cluster.toml"), { force: true });
  }
  await page.waitFor("the step's rows gone from the tree", `!(${row("kept-into")}) && !(${row("kept-cluster")})`);
}

/** SSH-374: a file that is whole but cannot be read for a moment (an antivirus, a program that
 *  synchronises folders) has the same size and time once it can, and its server comes back all the
 *  same. Held here with no sharing on Windows, and without its permission elsewhere. */
async function heldFileComesBack(page) {
  if (process.getuid?.() === 0) return log("NOT TESTED: root reads a file without its permission");
  const servers = join(dirs.personal, "servers");
  const file = join(servers, "held.toml");
  const other = join(servers, "held-other.toml");
  const text = (host) => `schema_version = 1\nhost = "${host}.example.test"\n`;
  const pinned = `[...document.querySelectorAll('.at-hand [role=option] .connection-name')].some((e) => e.textContent === 'held')`;
  const pin = (command) => driver.evaluate(`window.__TAURI_INTERNALS__.invoke('${command}', { key: { folder: null, id: 'held' } }).then(() => true)`);
  const hold = () => {
    if (process.platform === "win32") {
      // libuv's UV_FS_O_EXLOCK, which Node has no name for: opened sharing nothing.
      const handle = openSync(file, constants.O_RDWR | 0x10000000);
      return () => closeSync(handle);
    }
    chmodSync(file, 0o000);
    return () => chmodSync(file, 0o644);
  };
  let release = null;
  try {
    writeFileSync(file, text("held"));
    await pin("pin_connection");
    await page.waitFor("the server among the pinned ones", pinned, 10_000);
    release = hold();
    // Another file's change has the tree read meanwhile.
    writeFileSync(other, text("other"));
    await page.waitFor("the held file's server gone from the pinned ones", `!(${pinned})`, 10_000);
    release();
    release = null;
    await page.waitFor("the server back among the pinned ones", pinned, 10_000);
    log("a pinned server came back once its file could be read, with nothing written");
  } finally {
    release?.();
    await pin("unpin_connection").catch(() => {});
    rmSync(file, { force: true });
    rmSync(other, { force: true });
  }
  await page.waitFor("the step's servers gone from the tree", `![...document.querySelectorAll('.connection-tree .connection-name')].some((e) => e.textContent.startsWith('held'))`, 10_000);
}

/** SSH-314: a server moved from `smoke-live/deep` to `smoke-live` keeps what agents may do, and the
 *  cluster reached through it follows; that cluster stops its deletion, named; at the top, without
 *  the folder's user, it is another server for agents and the window says so; deleted, nothing is
 *  left for one put at its path. */
async function oneServer(page, agentsFile) {
  const servers = join(dirs.personal, "servers");
  const agents = () => readFileSync(agentsFile, "utf8");
  const access = (id) => writeFileSync(agentsFile, `${agents().trimEnd()}\n\n[[access]]\nserver = "${id}"\nrun_commands = true\n`);
  const closed = () => page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  const row = `[...document.querySelectorAll('.connection-tree [role=treeitem]')].find((e) => e.querySelector('.connection-name')?.textContent.startsWith('smoke-alone'))`;
  const moveTo = async (folder, from, to) => {
    await menuOn(page, "smoke-alone");
    await chooseInMenu(page, "Move to…");
    await page.waitForDialog("Move smoke-alone");
    await page.select("Folder", `\u0000${folder}`);
    await page.clickButton("Move connection");
    await closed();
    await movedInTree(page, "server", from, to);
  };
  const text = 'schema_version = 1\nhost = "alone.example.test"\n';
  writeFileSync(join(servers, "smoke-live", "deep", "smoke-alone.toml"), text);
  const cluster = join(dirs.personal, "clusters", "smoke-alone-cluster.toml");
  mkdirSync(dirname(cluster), { recursive: true });
  writeFileSync(cluster, 'schema_version = 1\ncontext = "c"\nnamespace = "shop"\nserver = "smoke-live/deep/smoke-alone"\n');
  access("smoke-live/deep/smoke-alone");
  await page.waitFor("the server in the tree", `!!(${row})`, 10_000);

  await moveTo("smoke-live", "smoke-live/deep/smoke-alone", "smoke-live/smoke-alone");
  if (!existsSync(join(servers, "smoke-live", "smoke-alone.toml"))) throw new Error("the server was not moved");
  if (agents().includes("deep/smoke-alone") || !agents().includes('server = "smoke-live/smoke-alone"')) throw new Error(`agent access did not follow the server: ${agents()}`);
  if (!readFileSync(cluster, "utf8").includes('server = "smoke-live/smoke-alone"')) throw new Error("the cluster did not follow the server it is reached through");

  await menuOn(page, "smoke-alone");
  await chooseInMenu(page, "Delete…");
  await page.waitForDialog("Delete connection?");
  await page.clickButton("Delete connection");
  await page.waitForDialog("these clusters are reached through it: smoke-alone-cluster");
  await page.clickButton("Cancel");
  await closed();
  if (!existsSync(join(servers, "smoke-live", "smoke-alone.toml"))) throw new Error("a server a cluster is reached through was deleted");
  rmSync(cluster);

  await moveTo("", "smoke-live/smoke-alone", "smoke-alone");
  await page.waitFor(
    "the window says agents have no access to it any more",
    `[...document.querySelectorAll('aside.sidebar *')].some((e) => e.children.length === 0 && e.textContent.includes('Agents no longer have access') && e.textContent.includes('smoke-alone'))`,
  );
  await page.shot("58-server-moved");
  if (agents().includes("smoke-alone")) throw new Error(`agents still have access to a server that is another now: ${agents()}`);

  access("smoke-alone");
  await menuOn(page, "smoke-alone");
  await chooseInMenu(page, "Delete…");
  await page.waitForDialog("Delete connection?");
  await page.clickButton("Delete connection");
  await closed();
  await page.waitFor("the server gone from the tree", `!(${row})`);
  if (existsSync(join(servers, "smoke-alone.toml"))) throw new Error("the server's file is still there");
  if (agents().includes("smoke-alone")) throw new Error("agent access was left at a deleted server's path");
}

/** SSH-319 (ADR-040): a server added where agents had access before starts without it, and the tree
 *  says so; what is left at another path with no server is listed in the MCP agents page's Security
 *  and removed there, after one question. Only `ssh/agents.toml` has something left: a password
 *  would be in the system's real keychain, and the core's tests do that with one in memory. */
async function leftAtPaths(page) {
  const agentsFile = join(dirs.personal, "ssh", "agents.toml");
  const agents = () => (existsSync(agentsFile) ? readFileSync(agentsFile, "utf8") : "schema_version = 1\n");
  const entry = (id, more = "") => `\n\n[[access]]\nserver = "${id}"\n${more}run_commands = true`;
  writeFileSync(agentsFile, `${agents().trimEnd()}${entry("smoke-left-new")}${entry("smoke-left-gone")}${entry("smoke-left-gone", "containers = true\n")}\n`);

  await page.clickButton("New connection…", { label: true });
  await page.waitFor("the connection dialog", `!!document.querySelector('dialog[open]')`);
  await page.fill("Name", "smoke-left-new");
  await page.fill("Host", "left.example.test");
  await page.clickButton("Add connection");
  await page.waitFor(
    "the tree says the access left at its path was removed",
    `[...document.querySelectorAll('aside.sidebar .sidebar-banner')].some((e) => e.innerText.includes('Agent access left by an earlier server at this path was removed.'))`,
  );
  await drawnAs(page, "the notice that the access left was removed", treeNotice("Agent access left by an earlier server"), "info");
  await page.shot("59-left-access-removed");
  if (!existsSync(join(dirs.personal, "servers", "smoke-left-new.toml"))) throw new Error("the server was not saved at the path where access was left");
  if (agents().includes("smoke-left-new")) throw new Error(`a new server started with the access left at its path: ${agents()}`);
  if (!agents().includes("smoke-left-gone")) throw new Error("the access left at another path was removed without asking");

  await openMcpPage(page, "Security");
  const row = `document.querySelector('#agents-panel tr[data-left="smoke-left-gone"]')`;
  await page.waitFor("the access with no server, on the server and in its containers", `${row}?.innerText.includes('On the server: Run commands') && ${row}.innerText.includes('In its containers: Run commands')`);
  if (await driver.evaluate(`!!document.querySelector('#agents-panel tr[data-left="smoke-left-new"]')`)) throw new Error("the new server is listed as access with no server");
  await page.shot("60-access-with-no-server");
  await page.accessible("the MCP agents page's access with no server");
  await page.clickButton("Remove the access at smoke-left-gone", { label: true });
  await page.waitForDialog("Remove this access?");
  await page.accessible("the question before removing access with no server");
  await page.clickButton("Remove access");
  await page.waitFor("the row gone", `!(${row})`);
  if (agents().includes("smoke-left-gone")) throw new Error(`the access with no server was not removed: ${agents()}`);
  await leaveMcpPage(page);
}

/** SSH-262: the Kubernetes tree's row in `panel` at `level` (1 a context, 2 a namespace, 3 a pod,
 *  4 a container) named `name`, as a script that finds it. */
function kubeRow(panel, level, name) {
  return `[...document.querySelectorAll('${panel} [role=tree] [role=treeitem][aria-level="${level}"]')].find((r) => r.querySelector('.connection-name')?.textContent === ${JSON.stringify(name)})`;
}

/** The pod rows in `panel` whose name starts with `prefix`, as a script that lists them. */
function kubePods(panel, prefix) {
  return `[...document.querySelectorAll('${panel} [role=tree] [role=treeitem][aria-level="3"]')].filter((r) => r.querySelector('.connection-name')?.textContent.startsWith(${JSON.stringify(prefix)}))`;
}

/** Expands a row of the Kubernetes tree with a click, as a person does, unless it is open. */
async function expandKube(page, panel, level, name) {
  await page.act(`the tree's ${name}`, kubeRow(panel, level, name), `(e) => { if (e.getAttribute('aria-expanded') !== 'true') e.click(); }`);
  await page.waitFor(`${name} expanded`, `${kubeRow(panel, level, name)}?.getAttribute('aria-expanded') === 'true'`);
}

/** Chooses `text` in the open menu. */
async function chooseInMenu(page, text) {
  await page.act(
    `the menu's "${text}"`,
    `[...document.querySelectorAll('.menu [role=menuitem]')].find((e) => e.textContent.trim() === ${JSON.stringify(text)} && e.getAttribute('aria-disabled') !== 'true')`,
    `(e) => e.click()`,
  );
}

/** What a team connection that names a user variable and a named secret reaches once its values
 *  are given: with a keychain it connects with the secret saved; with none, a `keychain:`
 *  reference cannot be read, and the session says so (SSH-83). */
function reachedOne(page) {
  return page.waitFor(
    "connected, or the keychain's absence",
    `(document.querySelector('dialog[open]')?.innerText.startsWith('Values for') && 'values') ||
     (document.querySelector('dialog[open]')?.innerText.startsWith('Password') && 'password') ||
     (document.querySelector('.tab-panel:not([hidden]) .session-status .session-state > span')?.innerText === 'Connected' && 'connected') ||
     (document.querySelector('.tab-panel:not([hidden]) .session-status')?.innerText.includes('no system keychain') && 'no-keychain') ||
     undefined`,
  );
}

/** SSH-355, SSH-358: a menu taller than the window (the Servers menu, with thirty folders and
 *  twelve servers more) stays inside it and scrolls: every item is reached with the arrows, each
 *  shown whole when it takes the focus, and lies under the pointer once scrolled to. A folder at
 *  the bottom edge opens its submenu inside the window, and scrolling the menu closes it. The last
 *  server opens with Enter. And a row's menu draws the focus ring on its focused item. The folders
 *  are written for the step and removed after it. */
async function tallMenu(page) {
  const servers = join(dirs.personal, "servers");
  const server = (name) => `schema_version = 1\nname = "${name}"\nhost = "smoke-menu.invalid"\nuser = "smoke"\n`;
  const two = (n) => String(n).padStart(2, "0");
  const written = [];
  const MENU = `document.querySelector('.title-bar > .menu')`;
  const ITEMS = `[...${MENU}.querySelectorAll(':scope > [role=menuitem]')]`;
  // Whole inside the window, a pixel of rounding aside.
  const INSIDE = `((e) => { const b = e.getBoundingClientRect(); return b.top >= -1 && b.left >= -1 && b.bottom <= innerHeight + 1 && b.right <= innerWidth + 1; })`;
  // What a click on the middle of `e` would reach.
  const UNDER_POINTER = `((e) => { const b = e.getBoundingClientRect(); return document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2)?.closest('[role=menuitem]') === e; })`;
  const press = (key) => `document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`;
  try {
    for (let n = 1; n <= 30; n += 1) {
      const folder = join(servers, `menu-folder-${two(n)}`);
      written.push(folder);
      mkdirSync(folder, { recursive: true });
      for (const each of [1, 2, 3]) writeFileSync(join(folder, `inside-${each}.toml`), server(`Inside ${two(n)}-${each}`));
    }
    for (let n = 1; n <= 12; n += 1) {
      const file = join(servers, `zz-menu-${two(n)}.toml`);
      written.push(file);
      writeFileSync(file, server(`Zz menu ${two(n)}`));
    }
    await page.waitFor("the step's servers in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Zz menu 12'))`);

    await page.clickButton("Servers");
    await page.waitFor("the Servers menu", `${MENU} && ${ITEMS}.length > 42`);
    await page.shot("01c-tall-menu");
    const menu = await driver.evaluate(
      `(() => { const m = ${MENU}; const b = m.getBoundingClientRect(); return { top: b.top, bottom: b.bottom, window: innerHeight, items: ${ITEMS}.length, all: m.scrollHeight, shown: m.clientHeight }; })()`,
    );
    if (menu.top < -1 || menu.bottom > menu.window + 1) throw new Error(`the Servers menu is not inside the window: ${JSON.stringify(menu)}`);
    if (menu.all <= menu.shown) throw new Error(`the Servers menu has nothing to scroll, so the step checks nothing: ${JSON.stringify(menu)}`);

    const missed = await driver.evaluate(
      `(() => { const missed = []; const items = ${ITEMS}; items[0].focus();
        for (const item of [...items.slice(1), items[0]]) { ${press("ArrowDown")};
          if (document.activeElement !== item || !${INSIDE}(item) || !${UNDER_POINTER}(item)) missed.push(item.textContent); }
        return missed; })()`,
    );
    if (missed.length > 0) throw new Error(`the arrows do not bring into sight: ${missed.join(", ")}`);
    log(`the Servers menu's ${menu.items} items, in ${menu.shown} of ${menu.all} pixels, are each reached with the arrows and lie under the pointer`);

    // The last folder, at the bottom edge.
    await driver.evaluate(
      `(() => { const last = ${ITEMS}.filter((e) => e.dataset.submenu !== undefined).at(-1); last.scrollIntoView({ block: 'end' }); last.focus({ preventScroll: true }); return true; })()`,
    );
    await driver.evaluate(press("ArrowRight"));
    const SUB = `${MENU}.querySelector(':scope > .menu')`;
    await page.waitFor("the folder's submenu, its first item focused", `${SUB}?.querySelector('[role=menuitem]') === document.activeElement`);
    await page.shot("01d-tall-menu-submenu");
    const cut = await driver.evaluate(
      `(() => { const s = ${SUB}; return !${INSIDE}(s) ? 'the submenu' : [...s.querySelectorAll('[role=menuitem]')].filter((e) => !${UNDER_POINTER}(e)).map((e) => e.textContent).join(); })()`,
    );
    if (cut !== "") throw new Error(`out of sight in a submenu opened at the bottom edge: ${cut}`);
    // Its own arrows do not scroll the menu under it, which would close it.
    await driver.evaluate(`(${press("ArrowDown")}, ${press("ArrowDown")}, true)`);
    await new Promise((done) => setTimeout(done, 300));
    if (!(await driver.evaluate(`document.activeElement === ${SUB}?.querySelectorAll('[role=menuitem]')[2]`))) throw new Error("the submenu's arrows do not reach its third item");
    // Scrolled to its end, the folder goes out of sight.
    const end = await driver.evaluate(`(() => { const m = ${MENU}; const before = m.scrollTop; m.scrollTop = m.scrollHeight; return m.scrollTop > before && m.scrollTop; })()`);
    if (end === false) throw new Error("the menu did not scroll to its end");
    await page.waitFor("the submenu closed by its menu's scroll", `!${SUB}`);
    if ((await driver.evaluate(`${MENU}.scrollTop`)) !== end) throw new Error("closing the submenu scrolled the menu back");
    log("a folder at the bottom edge opens its submenu inside the window, and scrolling the menu closes it");

    // The last item, chosen with Enter (a button's Enter is its click).
    const last = await page.mark("the menu's last server", `${ITEMS}.at(-1)`);
    await driver.pressEnter(last);
    await page.waitFor("the last server's tab", `[...document.querySelectorAll('[role=tab]')].some((t) => t.textContent.includes('Zz menu 12'))`);
    await page.closeTab("Zz menu 12");

    await menuOn(page, "Zz menu 01");
    await page.waitFor("the server's menu", `!!document.activeElement?.closest('.menu')`);
    await driver.evaluate(press("ArrowDown"));
    const ring = await driver.evaluate(`(() => { const s = getComputedStyle(document.activeElement); return s.outlineStyle + ' ' + s.outlineWidth; })()`);
    await page.shot("01e-menu-focus");
    if (ring !== "solid 2px") throw new Error(`a menu's focused item has no focus ring: ${ring}`);
    await driver.evaluate(press("Escape"));
    await page.waitFor("the menu closed", `!document.querySelector('.menu')`);
  } finally {
    for (const path of written) rmSync(path, { recursive: true, force: true });
  }
  await page.waitFor("the step's servers gone from the tree", `![...document.querySelectorAll('[role=treeitem]')].some((e) => /^(Zz menu|menu-folder)/.test(e.textContent))`);
}

/** SSH-376: a menu whose items change while it is open (a file of the connections is written) stays
 *  whole inside the window, and so does its submenu, beside its folder. The focused item keeps the
 *  focus and its place in sight, though items come before it; when it is gone, no other takes the
 *  focus, so Enter opens nothing, and the arrows go on from its place. A pointer at rest opens
 *  nothing either. */
async function menuGrows(page) {
  const servers = join(dirs.personal, "servers");
  const two = (n) => String(n).padStart(2, "0");
  const written = [];
  const write = (path) => {
    const file = join(servers, ...path.split("/"));
    if (!path.includes("/")) written.push(file);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, `schema_version = 1\nname = "${path.split("/").at(-1).replace(".toml", "")}"\nhost = "smoke-menu.invalid"\n`);
  };
  const MENU = `document.querySelector('.title-bar > .menu')`;
  const SUB = `${MENU}?.querySelector(':scope > .menu')`;
  const item = (name, menu = MENU) => `[...(${menu}?.querySelectorAll(':scope > [role=menuitem]') ?? [])].find((e) => e.textContent === ${JSON.stringify(name)})`;
  const press = (key) => driver.evaluate(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  /** As it is when `shown` appears, with no wait after it. */
  const state = (what, shown) =>
    page.waitFor(
      what,
      `(() => { if (!(${shown})) return false;
        const box = (e) => { const b = e.getBoundingClientRect(); return { top: b.top, bottom: b.bottom, left: b.left, right: b.right }; };
        const inside = (b) => b.top >= -1 && b.left >= -1 && b.bottom <= innerHeight + 1 && b.right <= innerWidth + 1;
        const m = ${MENU}; const s = ${SUB}; const f = document.activeElement; const own = f.closest('.menu');
        const folder = m.querySelector(':scope > [aria-expanded=true]');
        return { menu: box(m), menuInside: inside(box(m)), scrolls: m.scrollHeight > m.clientHeight, focused: own ? f.textContent : null, at: box(f).top, inSight: !!own && box(f).top >= box(own).top - 1 && box(f).bottom <= box(own).bottom + 1,
          sub: s && box(s), subInside: !!s && inside(box(s)), folder: folder && box(folder) }; })()`,
      10_000,
    );
  const must = (ok, what, seen) => {
    if (!ok) throw new Error(`${what}: ${JSON.stringify(seen)}`);
  };
  try {
    write("mm-chosen.toml");
    write("mm-gone.toml");
    write("mm-folder/inside-02.toml");
    await page.waitFor("the step's servers in the tree", `['mm-chosen', 'mm-gone', 'mm-folder'].every((name) => [...document.querySelectorAll('[role=treeitem] .connection-name')].some((e) => e.textContent === name))`);
    await page.clickButton("Servers");
    await page.waitFor("the Servers menu", `!!${item("mm-chosen")}`);
    await driver.evaluate(`(${item("mm-chosen")}.focus(), true)`);
    const small = await state("the menu with few items", "true");
    must(small.menuInside && !small.scrolls, "the menu is not small to begin with, so the step checks nothing", small);

    // Folders before the focused server, and servers before and after it.
    for (let n = 1; n <= 20; n += 1) write(`aa-folder-${two(n)}/one.toml`);
    for (let n = 1; n <= 25; n += 1) write(`zz-grow-${two(n)}.toml`);
    const grown = await state("the menu with every item", `${item("aa-folder-20")} && ${item("zz-grow-25")}`);
    must(grown.menuInside, "grown while it was open, the menu is not inside the window", grown);
    must(grown.scrolls, "the menu has nothing to scroll, so the step checks nothing", grown);
    must(grown.focused === "mm-chosen" && grown.inSight, "the focused item lost the focus, or is out of sight", grown);

    // In the middle of a menu that scrolls, its place on the screen stays.
    write("aa-before.toml");
    write("ab-before/one.toml");
    const kept = await state("two items more before it", `${item("aa-before")} && ${item("ab-before")}`);
    must(kept.focused === "mm-chosen" && Math.abs(kept.at - grown.at) <= 1, "the focused item moved as items came before it", { before: grown, now: kept });

    // A pointer at rest, over another item each time, opens nothing.
    const rests = (name) => driver.evaluate(`(${item(name)}.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, screenX: 5, screenY: 5 })), true)`);
    await rests("aa-folder-19");
    await rests("aa-folder-20");
    must(!(await driver.evaluate(`!!(${SUB})`)), "a pointer at rest opened a submenu", kept);

    // A folder at the bottom edge, whose submenu grows.
    await driver.evaluate(`(() => { const e = ${item("mm-folder")}; e.scrollIntoView({ block: 'end' }); e.focus({ preventScroll: true }); return true; })()`);
    await press("ArrowRight");
    await state("the submenu, its item focused", `${item("inside-02", SUB)} && document.activeElement === ${item("inside-02", SUB)}`);
    write("mm-folder/inside-01.toml");
    for (let n = 3; n <= 14; n += 1) write(`mm-folder/inside-${two(n)}.toml`);
    write("ac-before.toml");
    write("ad-before/one.toml");
    const sub = await state("the submenu with every item", `${item("inside-14", SUB)} && ${item("ad-before")}`);
    must(sub.subInside && sub.menuInside, "grown while it was open, the submenu is not inside the window", sub);
    must(sub.focused === "inside-02" && sub.inSight, "the submenu's focused item lost the focus, or is out of sight", sub);
    must(sub.folder && Math.abs(sub.sub.left - sub.folder.right) <= 2 && sub.sub.top <= sub.folder.bottom && sub.sub.bottom >= sub.folder.top, "the submenu is not beside its folder", sub);
    await page.shot("01f-menu-grown");
    await press("ArrowLeft");
    await page.waitFor("the focus back on the folder", `!(${SUB}) && document.activeElement === ${item("mm-folder")}`);

    // The focused item's server deleted: Enter opens no other, and the arrows go on from there.
    await driver.evaluate(`(${item("mm-chosen")}.focus(), true)`);
    await press("ArrowDown");
    const next = await driver.evaluate(`(document.activeElement.textContent === 'mm-gone' && ${MENU}.querySelectorAll(':scope > [role=menuitem]')[[...${MENU}.querySelectorAll(':scope > [role=menuitem]')].indexOf(document.activeElement) + 1].textContent)`);
    if (!next) throw new Error("the arrow did not reach the server to delete");
    rmSync(join(servers, "mm-gone.toml"));
    const gone = await state("the deleted server out of the menu", `!${item("mm-gone")}`);
    must(gone.menuInside && (await driver.evaluate(`document.activeElement === ${MENU}`)), "with its focused item gone, the focus is not the menu's own", gone);
    await driver.pressEnter(await page.mark("the menu", MENU));
    await new Promise((done) => setTimeout(done, 300));
    if (!(await driver.evaluate(`!!${MENU} && !document.querySelector('[role=tab]')`))) throw new Error("Enter opened something with the focused server gone");
    await press("ArrowDown");
    const after = await driver.evaluate(`document.activeElement.textContent`);
    if (after !== next) throw new Error(`the arrow went to ${after}, not to ${next}, after the server that is gone`);
    await press("ArrowUp");
    if ((await driver.evaluate(`document.activeElement.textContent`)) !== "mm-chosen") throw new Error("the arrows do not go on from the place of the server that is gone");
    await press("Escape");
    await page.waitFor("the menu closed", `!document.querySelector('.menu')`);
    log("a menu and its submenu stay inside the window as their items change, and the focused item keeps its place");
  } finally {
    await driver.evaluate(`(window.dispatchEvent(new Event('blur')), true)`).catch(() => {});
    for (const path of written) rmSync(path, { force: true });
    for (const name of readdirSync(servers)) if (/^(aa-folder-\d\d|ab-before|ad-before|mm-folder)$/.test(name)) rmSync(join(servers, name), { recursive: true, force: true });
  }
  await page.waitFor("the step's servers gone from the tree", `![...document.querySelectorAll('[role=treeitem] .connection-name')].some((e) => /^(a[a-d]-|mm-|zz-grow)/.test(e.textContent))`);
}

/** SSH-382: the type of a new key is changed before the core answers which file to propose for the
 *  first one, and that answer comes last: the file proposed is still the one of the type chosen. */
async function keyFileOfItsType(page) {
  const DIALOG = `[...document.querySelectorAll('dialog[open]')].at(-1)`;
  // With a number after it when the person running this has a key of that name.
  const proposed = `[...${DIALOG}.querySelectorAll('input')].map((i) => i.value.match(/id_[a-z0-9_]+$/)?.[0].replace(/_[0-9]+$/, '')).find(Boolean)`;
  await page.clickButton("Settings", { label: true });
  await page.clickButton("Keys and agents");
  try {
    await driver.evaluate(`(() => { const real = window.fetch; const held = { let: null, given: false, asked: 0, end: () => { window.fetch = real; } };
      const until = new Promise((done) => { held.let = done; }); window.__heldPath = held;
      window.fetch = async (url, init) => {
        const first = String(url).endsWith('/suggested_key_path') && (held.asked += 1) === 1;
        const answer = await real(url, init);
        if (!first) return answer;
        const body = await answer.text();
        await until;
        const late = { headers: answer.headers, json: async () => JSON.parse(body), text: async () => body };
        setTimeout(() => { held.given = true; }, 100);
        return late;
      };
      return true; })()`);
    await page.clickButton("Generate a key…");
    await page.waitFor("the first type's file asked for", `window.__heldPath.asked === 1 && ${DIALOG}.querySelector('input[type=radio][value=ed25519]')?.checked`);
    await page.act("the type post-quantum hybrid", `${DIALOG}.querySelector('input[type=radio][value=mldsa44Ed25519]')`, "(e) => e.click()");
    await page.waitFor("the file proposed for the hybrid key", `${proposed} === 'id_mldsa44_ed25519'`);
    await driver.evaluate(`(window.__heldPath.let(), true)`);
    await page.waitFor("the first type's answer, given last", `window.__heldPath.given`);
    const now = await driver.evaluate(proposed);
    if (now !== "id_mldsa44_ed25519") throw new Error(`the hybrid key's file is proposed as ${now}, another type's`);
    // The type chosen after it is still followed.
    await page.act("the type Ed25519", `${DIALOG}.querySelector('input[type=radio][value=ed25519]')`, "(e) => e.click()");
    await page.waitFor("the file proposed for Ed25519", `${proposed} === 'id_ed25519'`);
    log("the file proposed for a new key is the one of its type, though the first type's answer came last");
  } finally {
    await driver.evaluate(`(window.__heldPath?.let(), window.__heldPath?.end(), delete window.__heldPath)`).catch(() => {});
  }
  for (let open = 2; open > 0; open -= 1) {
    await driver.evaluate(`(${DIALOG}.dispatchEvent(new Event('cancel', { cancelable: true })), true)`);
    await page.waitFor("the dialog closed", `document.querySelectorAll('dialog[open]').length === ${open - 1}`);
  }
}

/** SSH-354: the palette's selected option is always in sight: after ↓ past the visible part, after
 *  ↑ from the first to the last, and back round to the first. A new search starts at the top of
 *  the list, and one with no match names no list. The focus never leaves the field. */
async function paletteScrolls(page) {
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  const field = await page.mark("the palette's field", `document.querySelector('dialog[open] .palette-search')`);
  const press = async (key, times = 1) => {
    for (let n = 0; n < times; n += 1) await driver.pressKey(field, key);
  };
  const state = () =>
    driver.evaluate(`(() => { const list = document.querySelector('.palette-list'); const l = list.getBoundingClientRect();
      const options = [...list.querySelectorAll('[role=option]')]; const at = options.findIndex((o) => o.getAttribute('aria-selected') === 'true');
      const o = options[at].getBoundingClientRect(); const field = document.querySelector('dialog[open] .palette-search');
      return { at, last: options.length - 1, scrolled: list.scrollTop, more: list.scrollHeight - list.clientHeight, inside: o.top >= l.top - 1 && o.bottom <= l.bottom + 1,
        named: field.getAttribute('aria-activedescendant') === options[at].id, focused: document.activeElement === field }; })()`);
  const inSight = async (what, at) => {
    const now = await state();
    if (now.at !== at || !now.inside || !now.named || !now.focused) throw new Error(`${what}: the selected option should be number ${at}, in sight: ${JSON.stringify(now)}`);
    return now;
  };
  const first = await inSight("the palette just opened", 0);
  if (first.more <= 0) throw new Error("the palette's list has nothing to scroll, so the step checks nothing");
  await press("ArrowDown", 20);
  const down = await inSight("20 presses of ↓", 20);
  if (down.scrolled === 0) throw new Error("20 presses of ↓ do not go past the visible part, so the step checks nothing");
  await page.shot("16b-palette-scrolled");
  await press("ArrowUp", 20);
  await inSight("↑ back to the first", 0);
  await press("ArrowUp");
  await inSight("↑ from the first", first.last);
  await driver.typeInto(field, "s");
  await page.waitFor("the list of the new search", `document.querySelectorAll('.palette-list [role=option]').length < ${first.last + 1}`);
  const typed = await inSight("a new search", 0);
  if (typed.scrolled !== 0) throw new Error(`a new search leaves the list scrolled: ${JSON.stringify(typed)}`);
  await press("ArrowUp");
  await press("ArrowDown");
  await inSight("↓ from the last", 0);
  await driver.typeInto(field, "zzqx");
  await page.waitFor("no match", `!document.querySelector('.palette-list')`);
  const named = await driver.evaluate(`document.querySelector('dialog[open] .palette-search').getAttribute('aria-controls')`);
  if (named) throw new Error(`with no match, the field names a list that is not there: ${named}`);
  await driver.evaluate(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
  await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);
  log(`the palette keeps the selected one of its ${first.last + 1} options in sight, both ways and round the ends`);
}

/** SSH-377: with the palette open, servers come and go before its selected entry. That one stays
 *  selected and in sight, and Enter runs it. When it is gone nothing is selected and Enter runs
 *  nothing; back, it is selected again; else the arrows go on from its place. */
async function paletteListChanges(page) {
  const servers = join(dirs.personal, "servers");
  const names = ["pp-before", "pp-chosen", "pp-gone"];
  const file = (name) => join(servers, `${name}.toml`);
  const write = (name) => writeFileSync(file(name), `schema_version = 1\nhost = "127.0.0.1"\nport = 1\n`);
  const pin = (command, name) => driver.evaluate(`window.__TAURI_INTERNALS__.invoke('${command}', { key: { folder: null, id: '${name}' } }).then(() => true)`);
  const PINNED = `[...document.querySelectorAll('.at-hand [role=option] .connection-name')].map((e) => e.textContent)`;
  const OPTIONS = `[...document.querySelectorAll('.palette-list [role=option]')]`;
  const entry = (name) => `${OPTIONS}.find((o) => o.querySelector('.palette-title').textContent === 'Open ${name}')`;
  const open = async () => {
    await driver.evaluate(
      `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
    );
    await page.waitForDialog("Show all commands");
    return page.mark("the palette's field", `document.querySelector('dialog[open] .palette-search')`);
  };
  /** As it is when `shown` appears, with no wait after it. */
  const state = (what, shown) =>
    page.waitFor(
      what,
      `(() => { if (!(${shown})) return false;
        const list = document.querySelector('.palette-list'); const l = list.getBoundingClientRect(); const options = ${OPTIONS};
        const on = options.filter((o) => o.getAttribute('aria-selected') === 'true'); const o = on[0]?.getBoundingClientRect();
        return { selected: on.map((e) => e.querySelector('.palette-title').textContent), at: options.indexOf(on[0]), scrolled: list.scrollTop,
          visible: options.filter((e) => e.getBoundingClientRect().bottom <= l.bottom + 1).length, inSight: !!o && o.top >= l.top - 1 && o.bottom <= l.bottom + 1,
          named: document.querySelector('dialog[open] .palette-search').getAttribute('aria-activedescendant') === (on[0]?.id ?? null) }; })()`,
      10_000,
    );
  const must = (ok, what, seen) => {
    if (!ok) throw new Error(`${what}: ${JSON.stringify(seen)}`);
  };
  const selects = (now, title) => now.selected.length === 1 && now.selected[0] === title && now.inSight && now.named;
  const down = async (field, times) => {
    for (let n = 0; n < times; n += 1) await driver.pressKey(field, "ArrowDown");
  };
  try {
    names.forEach(write);
    for (const name of names) await pin("pin_connection", name);
    await page.waitFor("the step's servers among the pinned ones", `${JSON.stringify(names)}.every((name) => ${PINNED}.includes(name))`, 10_000);
    rmSync(file("pp-before"));
    await page.waitFor("the first of them gone", `!${PINNED}.includes('pp-before')`, 10_000);

    // The last entry in sight of a list not scrolled yet: one more before it pushes it out.
    let field = await open();
    const opened = await state("the palette just opened", `${entry("pp-chosen")}`);
    must(opened.at === 0 && opened.scrolled === 0, "the palette does not open with its first entry selected", opened);
    await down(field, opened.visible - 1);
    const last = await state("the last entry in sight", "true");
    must(last.at === opened.visible - 1 && last.scrolled === 0 && last.inSight, "the last entry in sight is not selected, so the step checks nothing", last);
    write("pp-before");
    const pushed = await state("a server more before it", `${entry("pp-before")}`);
    must(pushed.at === last.at + 1 && selects(pushed, last.selected[0]), "the selected entry is another, or out of sight, once a server came before it", { last, pushed });
    await page.shot("16c-palette-list-changed");
    await driver.evaluate(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
    await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);

    // The selected server goes: nothing is selected, and Enter runs nothing.
    field = await open();
    await down(field, await driver.evaluate(`${OPTIONS}.indexOf(${entry("pp-gone")})`));
    must(selects(await state("the server to delete", "true"), "Open pp-gone"), "the arrows did not reach the server to delete", null);
    const after = await driver.evaluate(`${OPTIONS}[${OPTIONS}.indexOf(${entry("pp-gone")}) + 1].querySelector('.palette-title').textContent`);
    rmSync(file("pp-gone"));
    const gone = await state("the deleted server out of the palette", `!${entry("pp-gone")}`);
    must(gone.selected.length === 0 && gone.named, "with the selected server gone, another entry is selected", gone);
    await driver.pressEnter(field);
    await new Promise((done) => setTimeout(done, 300));
    if (!(await driver.evaluate(`!!document.querySelector('dialog[open] .palette-list') && !document.querySelector('[role=tab]')`))) throw new Error("Enter ran something with the selected server gone");
    write("pp-gone");
    const back = await state("the server back in the palette", `${entry("pp-gone")}`);
    must(selects(back, "Open pp-gone"), "the server that came back is not selected again", back);
    rmSync(file("pp-gone"));
    await state("the server out of the palette again", `!${entry("pp-gone")}`);
    await driver.pressKey(field, "ArrowDown");
    const next = await state("↓ after the server that is gone", "true");
    must(selects(next, after), `↓ does not go to ${after}, the entry now at its place`, next);
    await driver.pressKey(field, "ArrowUp");
    const chosen = await state("↑ to the server before", "true");
    must(selects(chosen, "Open pp-chosen"), "↑ does not go to the server before the one that is gone", chosen);

    // A server before the selected one goes: Enter opens the selected one.
    rmSync(file("pp-before"));
    const moved = await state("the server before it gone", `!${entry("pp-before")}`);
    must(selects(moved, "Open pp-chosen"), "the selected server is another once one before it went", moved);
    await driver.pressEnter(field);
    const tab = await page.waitFor("the tab that Enter opened", `document.querySelector('[role=tab][aria-selected=true]')?.textContent`);
    if (!tab.includes("pp-chosen")) throw new Error(`Enter opened ${tab}, not pp-chosen`);
    await page.closeTab("pp-chosen");
    log("the palette keeps its selected entry as servers come and go before it, and Enter runs no other");
  } finally {
    await driver.evaluate(`(document.querySelector('dialog[open]')?.dispatchEvent(new Event('cancel', { cancelable: true })), true)`).catch(() => {});
    for (const name of names) {
      await pin("unpin_connection", name).catch(() => {});
      rmSync(file(name), { force: true });
    }
  }
  await page.waitFor("the step's servers gone from the tree", `![...document.querySelectorAll('.connection-tree .connection-name')].some((e) => e.textContent.startsWith('pp-'))`);
}

/** SSH-235: the window draws its own title bar. It has no system decorations and no menu bar:
 *  on Windows a menu bar is the window's own (GetMenu answers 0 without one); on Linux it would
 *  sit above the page, inside the window, so the window's inside is as tall as the page. Its
 *  buttons are there, New connection is not (it is the side panel's, SSH-271), and on Windows
 *  maximise and restore work (under Linux's xvfb there is no window manager to maximise a
 *  window). The search opens the palette. macOS is not run here. */
async function titleBar(page) {
  const LABEL = `window.__TAURI_INTERNALS__.metadata.currentWindow.label`;
  const decorated = await driver.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:window|is_decorated', { label: ${LABEL} })`);
  if (decorated !== false) throw new Error(`the window has the system's decorations: ${decorated}`);
  if (windows) {
    const app = realpathSync(config.app).replaceAll("'", "''");
    // The app's windows by their class ("Tauri Window"): a process's MainWindowHandle is only
    // ever a window that is shown, and the tests' are not (smoke/offscreen.mjs).
    const script = `Add-Type -Namespace Smoke -Name User -MemberDefinition '
        [DllImport("user32.dll")] public static extern System.IntPtr GetMenu(System.IntPtr hWnd);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindowEx(System.IntPtr parent, System.IntPtr after, string name, System.IntPtr title);
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr hWnd, out uint pid);';
      $ids = @(Get-Process | Where-Object { $_.Path -ieq '${app}' } | ForEach-Object { $_.Id });
      $found = 'no window'; $window = [IntPtr]::Zero;
      while (($window = [Smoke.User]::FindWindowEx([IntPtr]::Zero, $window, 'Tauri Window', [IntPtr]::Zero)) -ne [IntPtr]::Zero) {
        $owner = [uint32]0; [void][Smoke.User]::GetWindowThreadProcessId($window, [ref]$owner);
        if ($ids -contains $owner) { $found = [Smoke.User]::GetMenu($window).ToInt64(); break }
      }
      $found`;
    const menu = execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8", timeout: 60_000, windowsHide: true }).trim();
    if (menu !== "0") throw new Error(`the window has a menu bar (GetMenu answered ${menu})`);
  } else {
    const sizes = await driver.evaluate(
      `window.__TAURI_INTERNALS__.invoke('plugin:window|inner_size', { label: ${LABEL} })
        .then((inside) => ({ inside: inside.height, page: Math.round(window.innerHeight * window.devicePixelRatio) }))`,
    );
    if (Math.abs(sizes.inside - sizes.page) > 2) throw new Error(`the window is ${sizes.inside} pixels tall inside but its page ${sizes.page}: a menu bar above it?`);
  }
  log("the window has no system decorations and no menu bar");
  const BAR = `document.querySelector('.title-bar')`;
  const named = (label) => `[...${BAR}.querySelectorAll('button')].some((b) => b.getAttribute('aria-label') === ${JSON.stringify(label)})`;
  await page.waitFor("the title bar with its buttons", `${BAR} && ${named("Minimize")} && ${named("Maximize")} && ${named("Close window")}`);
  // New connection and its arrow are the side panel's only (SSH-271).
  const duplicated = await driver.evaluate(`${named("New connection…")} || ${named("More ways to add a connection")}`);
  if (duplicated !== false) throw new Error("the title bar has New connection or its arrow: they are the side panel's only");
  const inPanel = await driver.evaluate(
    `[...document.querySelectorAll('aside.sidebar button')].filter((b) => ['New connection…', 'More ways to add a connection'].includes(b.getAttribute('aria-label'))).length`,
  );
  if (inPanel !== 2) throw new Error(`the side panel has ${inPanel} of New connection and its arrow, not both`);
  log("the title bar has no New connection; the side panel has it with its arrow");
  await page.shot("01b-title-bar");
  if (windows) {
    const MAXIMIZED = `window.__TAURI_INTERNALS__.invoke('plugin:window|is_maximized', { label: ${LABEL} })`;
    const SIZE = `[window.innerWidth, window.innerHeight].join(' × ')`;
    const before = await driver.evaluate(SIZE);
    await page.clickButton("Maximize", { label: true });
    await page.waitFor("the window maximised, its button saying Restore", `${MAXIMIZED}.then((m) => m && ${named("Restore")})`);
    await page.clickButton("Restore", { label: true });
    await page.waitFor("the window restored", `${MAXIMIZED}.then((m) => !m && ${named("Maximize")})`);
    // The steps after this one count on the window's height (the rows a file list draws).
    await page.waitFor(`the window's size as it was, ${before}`, `${SIZE} === ${JSON.stringify(before)}`);
    log(`the title bar's button maximised the window and restored it to ${before}`);
  }
  const search = await page.mark("the title bar's search", `${BAR}.querySelector('.title-bar-search')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(search)}).click()`);
  await page.waitForDialog("Show all commands");
  await driver.evaluate(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
  await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);
  log("the title bar's search opened the palette");
}

/** What every run does first, whichever steps it runs. */
async function start(page) {
  // Two personal servers, and the personal cluster entry after them (SSH-199).
  await page.waitFor(
    "the connections",
    `document.querySelectorAll('[role=treeitem]').length === 3 && document.querySelectorAll('[role=treeitem]')[2].textContent.startsWith('shop')`,
  );
  await page.shot("01-started");
  // SSH-197: with no tab open, the welcome screen, its first command the primary one.
  await page.waitFor("the welcome screen", `document.querySelector('.welcome .welcome-actions .button-primary')?.textContent.startsWith('New connection')`);
  await page.accessible("the welcome screen");
}

/** SSH-199: a team folder's cluster entry, in the tree under the folder's group, opens in the
 *  Kubernetes view, its tree open at its context and namespace (SSH-262); a pulled change to its namespace shows the
 *  review before it opens, and once accepted it opens at the new one. Without a kubectl or a
 *  cluster answering, the view is checked by its heading alone, and the log says so. */
async function teamClusterEntry(page) {
  const panel = "#kubernetes-panel";
  const row = `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith('Panes'))`;
  // The side panel opened again has the team folder's group closed: open it as the keyboard does.
  const showGroup = async () => {
    if (await driver.evaluate(`!!${row}`)) return;
    const group = await page.mark("the team folder's group", `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith('smoke-team'))`);
    await driver.evaluate(
      `(() => { document.querySelector(${JSON.stringify(group)}).click(); const tree = document.querySelector('[role=tree]'); tree.focus();
                tree.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true })); })()`,
    );
    await page.waitFor("the team folder's group open", `!!${row}`);
  };
  await showGroup();
  await page.waitFor("the team folder's cluster in the tree, at its namespace", `${row}?.textContent.includes('spelaion-panes')`);
  const [host, port] = (process.env.SMOKE_K3S ?? "127.0.0.1:24260").split(":");
  const kube = (await driver.evaluate(`!!document.querySelector('.activity-button[aria-controls="kubernetes-panel"]')`)) && (await listening(host, port));
  if (!kube) log("SKIPPED in part: no kubectl or no cluster answering: the cluster's view is checked by its heading alone");
  const opensAt = async (namespace) => {
    await page.waitFor("the cluster's view", `document.querySelector('${panel} h2')?.textContent === 'Kubernetes: Panes'`);
    if (!kube) return;
    // SSH-262: the tree starts open at the entry's context and namespace.
    await page.waitFor("the entry's context, open", `${kubeRow(panel, 1, "admin")}?.getAttribute('aria-expanded') === 'true'`);
    await page.waitFor(`the entry's namespace, ${namespace}, open`, `${kubeRow(panel, 2, namespace)}?.getAttribute('aria-expanded') === 'true'`);
  };
  const back = async () => {
    await page.clickButton("Connections", { label: true });
    await page.waitFor("the connections", `!!document.querySelector('#connections-panel')`);
  };
  await menuOn(page, "Panes");
  await page.clickButton("Open in Kubernetes");
  await opensAt("spelaion-panes");
  if (kube) {
    await page.waitFor("trio's three pods, the first one selected", `${kubePods(panel, "trio-")}.length === 3 && ${kubePods(panel, "trio-")}[0].getAttribute('aria-selected') === 'true'`);
  }
  await page.shot("11e-team-cluster");
  await back();
  // A pull changes its namespace: the review comes before it opens.
  writeFileSync(dirs.teamCluster, teamCluster("default"));
  await page.waitFor("the folder saying it has a change to review", groupSays("Changes to review: 1"));
  await showGroup();
  await page.waitFor("the entry saying it is to review", `${row}?.textContent.includes('To review')`);
  await menuOn(page, "Panes");
  await page.clickButton("Open in Kubernetes");
  const review = await page.waitForDialog("spelaion-panes");
  if (!review.startsWith("Changes in smoke-team") || !review.includes("default")) {
    throw new Error(`the review does not show the namespace before and after: ${review}`);
  }
  if (await driver.evaluate(`!!document.querySelector('${panel}')`)) throw new Error("the cluster opened before its change was reviewed");
  await page.clickButton("Accept all (1)");
  await page.waitForDialog("Nothing changed since you trusted this folder.");
  await page.clickButton("Close");
  await opensAt("default");
  log("the team folder's cluster opened at its namespace, and at the new one once its change was reviewed");
  await back();
  // The tree as the next steps found it: the team folder's group open.
  await showGroup();
}

/** ADR-031: a team folder's snippet that a pull adds is not offered until its folder's review is
 *  accepted; then the palette offers it, and its dialog shows the line a team server's session
 *  gets (its `${server.host}` that server's) before Send. Changed by another pull, it is offered
 *  no more; changed back to what was reviewed, nothing is left to review for the next steps. */
async function teamSnippet(page) {
  const file = join(dirs.team, ".spelaion", "snippets", "smoke.toml");
  const reviewed = `schema_version = 1\nname = "Smoke team snip"\nline = ${JSON.stringify(SHELL.teamSnip)}\n`;
  const PALETTE_ENTRY = `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith('Send team snippet: Smoke team snip'))`;
  const openPalette = async () => {
    await driver.evaluate(
      `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
    );
    await page.waitForDialog("Show all commands");
    await driver.typeInto(await page.mark("the palette's field", `document.querySelector('dialog[open] .palette-search')`), "smoke team snip");
  };
  const notOffered = async (why) => {
    await openPalette();
    // The palette lists what it has at once: a moment for a list read again to arrive.
    await new Promise((done) => setTimeout(done, 1_000));
    if (await driver.evaluate(`!!(${PALETTE_ENTRY})`)) throw new Error(`the team snippet is offered ${why}`);
    await driver.evaluate(`document.querySelector('dialog[open] .dialog-close').click()`);
    await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);
  };

  mkdirSync(join(dirs.team, ".spelaion", "snippets"), { recursive: true });
  writeFileSync(file, reviewed);
  await page.waitFor("the folder saying it has a change to review", groupSays("Changes to review: 1"));
  await notOffered("before its review is accepted");
  await page.clickButton("Review changes…");
  const review = await page.waitForDialog("Smoke team snip");
  if (!review.startsWith("Changes in smoke-team") || !review.includes("team-snip-")) {
    throw new Error(`the review does not show the new snippet's name and line: ${review}`);
  }
  await page.shot("11f-team-snippet-review");
  await page.clickButton("Accept all (1)");
  await page.waitForDialog("Nothing changed since you trusted this folder.");
  await page.clickButton("Close");
  await page.waitFor("nothing left to review", `!document.querySelector('dialog[open]') && !(${groupSays("Changes to review")})`);

  await page.open("Team web");
  await page.waitForDialog("Password");
  await page.answerSecret(config.password, "Log in");
  await page.waitForStatus("Connected");
  await openPalette();
  const entry = await page.mark("the palette's team snippet", PALETTE_ENTRY);
  await driver.evaluate(`document.querySelector(${JSON.stringify(entry)}).click()`);
  const line = SHELL.teamSnipSent(config.host);
  await page.waitFor(
    "the team snippet's dialog, with the line the team server's session gets",
    `[...document.querySelectorAll('dialog[open] .snippet-preview-line')].map((e) => e.textContent).join('|') === ${JSON.stringify(line)}`,
  );
  await page.shot("11g-team-snippet-dialog");
  const send = await page.mark("the dialog's Send", `[...document.querySelectorAll('dialog[open] .button-primary')].find((e) => e.textContent === 'Send')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(send)}).click()`);
  await page.waitFor("the dialog closed", `!document.querySelector('dialog[open]')`);
  const answer = `team-snip-${config.host}-47`;
  await page.waitFor(
    `"${answer}" in the terminal`,
    `[...document.querySelectorAll('.tab-panel:not([hidden]) .terminal-host .xterm-rows > div')].some((r) => r.textContent.trim() === ${JSON.stringify(answer)})`,
  );
  log("the team snippet was offered once its review was accepted, and reached the team server's session");

  // Another pull changes its line: it is offered no more until that is reviewed.
  writeFileSync(file, 'schema_version = 1\nname = "Smoke team snip"\nline = "echo changed-$$((40 + 8))"\n');
  await page.waitFor("the folder saying it has a change to review", groupSays("Changes to review: 1"));
  await notOffered("after its line changed");
  log("the changed team snippet was not offered");
  writeFileSync(file, reviewed);
  await page.waitFor("nothing left to review", `!(${groupSays("Changes to review")})`);
  await page.closeTab("Team web", { asks: true });
}

/** SSH-101: the person's own clusters, a view of the side panel through the settings' kubectl,
 *  driven from the keyboard. The palette shows it; the tree (SSH-262) is expanded with clicks,
 *  the left and right arrows close and open a level; trio's pods are filtered down to one, the
 *  arrow goes from the filter to the tree, End to the pod, and Enter opens that pod's shell in a
 *  tab of its own, where a typed line reaches the pod; Shift+F10 opens the pod's menu, whose
 *  Open all pods of trio opens all three in one input group; Escape hides the view. Against testing/docker's k3s (SMOKE_K3S, with `--profile kube`) through
 *  SMOKE_KUBECTL or kubectl on the PATH; without either it says it was skipped. */
async function localKubernetes(page) {
  const button = `document.querySelector('.activity-button[aria-controls="kubernetes-panel"]')`;
  if (!(await driver.evaluate(`!!${button}`))) {
    log("SKIPPED: no kubectl here (SMOKE_KUBECTL, or kubectl on the PATH): the person's clusters are not offered");
    return;
  }
  const [host, port] = (process.env.SMOKE_K3S ?? "127.0.0.1:24260").split(":");
  if (!(await listening(host, port))) {
    log(`SKIPPED: no cluster answers at ${host}:${port} (SMOKE_K3S, testing/docker's --profile kube)`);
    return;
  }
  const panel = "#kubernetes-panel";
  const keydown = (selector, key) =>
    driver.evaluate(
      `(() => { const e = document.querySelector(${JSON.stringify(selector)}); e.focus();
                e.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true })); })()`,
    );
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  const command = await page.mark(
    "the palette's Show or hide your Kubernetes clusters",
    `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith("Show or hide your Kubernetes clusters"))`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(command)}).click()`);
  // SSH-262: the tree, expanded with a click; the keys close and open a level.
  await expandKube(page, panel, 1, "admin");
  await expandKube(page, panel, 2, "spelaion-panes");
  const names = await page.waitFor(
    "trio's three pods, running",
    `(() => { const rows = ${kubePods(panel, "trio-")};
              return rows.length === 3 && rows.every((r) => r.textContent.includes('Running')) && rows.map((r) => r.querySelector('.connection-name').textContent).join(' '); })()`,
  );
  await page.shot("23-local-kubernetes");
  const tree = `${panel} [role=tree]`;
  const selectedName = `document.querySelector('${tree} [role=treeitem][aria-selected=true] .connection-name')?.textContent`;
  await keydown(tree, "Home");
  await page.waitFor("the context selected", `${selectedName} === 'admin'`);
  await keydown(tree, "ArrowLeft");
  await page.waitFor("the context closed by the left arrow", `${kubeRow(panel, 1, "admin")}?.getAttribute('aria-expanded') === 'false' && ${kubePods(panel, "trio-")}.length === 0`);
  await keydown(tree, "ArrowRight");
  await page.waitFor("the context open again by the right arrow, its pods kept", `${kubePods(panel, "trio-")}.length === 3`);
  const pod = names.split(" ")[1];
  const filter = await page.mark("the tree's filter", `document.querySelector('${panel} input[type=search]')`);
  await driver.typeInto(filter, pod.slice(-5));
  await page.waitFor(
    `the filter keeping ${pod} alone`,
    `(() => { const rows = [...document.querySelectorAll('${tree} [role=treeitem][aria-level="3"]')];
              return rows.length === 1 && rows[0].querySelector('.connection-name').textContent === ${JSON.stringify(pod)}; })()`,
  );
  // The arrow goes from the filter to the tree, and down to the pod; Enter opens its shell.
  await keydown(filter, "ArrowDown");
  await page.waitFor("the tree focused", `document.activeElement?.getAttribute('role') === 'tree'`);
  await keydown(tree, "End");
  await page.waitFor(`${pod} selected`, `${selectedName} === ${JSON.stringify(pod)}`);
  await keydown(tree, "Enter");
  await page.waitFor(
    `a tab of ${pod}'s shell, in front`,
    `document.querySelector('[role=tab][aria-selected=true]')?.textContent.includes(${JSON.stringify(pod)}) && !!document.querySelector('.tab-panel:not([hidden]) .terminal-host')`,
  );
  await page.waitFor("the pod's prompt", `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => /[#$] *$/.test(r.textContent.trimEnd()))`);
  await page.typeInTerminal("echo kube-local-$((6*7)) $HOSTNAME");
  await page.waitForTerminal(`kube-local-42 ${pod}`);
  await page.shot("24-local-pod-shell");
  log(`a shell of ${pod} opened from the keyboard through this machine's kubectl`);
  await page.closeTab(pod, { asks: true });
  // Shift+F10 opens the pod's menu; its Open all pods of trio opens all of it, each pod in a
  // pane, in one input group.
  await driver.evaluate(
    `(() => { const e = document.querySelector(${JSON.stringify(tree)}); e.focus();
              e.dispatchEvent(new KeyboardEvent('keydown', { key: 'F10', shiftKey: true, bubbles: true, cancelable: true })); })()`,
  );
  const items = await page.waitFor("the pod's menu", `[...document.querySelectorAll('.menu [role=menuitem]')].map((e) => e.textContent.trim()).join(' | ')`);
  if (items !== "Shell | View logs | Forward a port… | Open all pods of trio") throw new Error(`the pod's menu holds ${items}`);
  await chooseInMenu(page, "Open all pods of trio");
  const panes = `document.querySelectorAll('.tab-panel:not([hidden]) .pane')`;
  await page.waitFor(
    "three panes in one tab, each marked as one of an input group of three",
    `${panes}.length === 3 && [...${panes}].every((p) => /^Input group \\d+ · sessions: 3$/.test(p.querySelector('.group-mark')?.textContent ?? ''))`,
  );
  const leader = await driver.evaluate(`document.querySelector('[role=tab][aria-selected=true]')?.textContent.trim().match(/trio-[a-z0-9-]+/)?.[0] ?? ''`);
  if (!leader) throw new Error("the workload's tab is not named after a pod");
  await page.closeTab(leader, { asks: true });
  // Escape hides the view.
  await keydown(tree, "Escape");
  await page.waitFor("the person's clusters hidden", `!document.querySelector('${panel}')`);
  await page.clickButton("Connections", { label: true });
  await page.waitFor("the connections", `!!document.querySelector('#connections-panel')`);
}

/** SSH-128: a tool of the person's, written in Settings' Tools, opens a server whose file says it
 *  opens in it, with Enter in the tree, instead of a terminal. The stand-in is this Node, running
 *  a script that writes the arguments it was given: the server's values arrive each as one
 *  argument, from a list, never through a shell. The palette offers the same server's tool. */
async function externalTool(page) {
  const script = join(dirs.top, "stand-in.mjs");
  const out = join(dirs.top, "stand-in-args.json");
  writeFileSync(
    script,
    'import { writeFileSync } from "node:fs";\nwriteFileSync(process.argv[2], JSON.stringify(process.argv.slice(3)));\n',
  );
  const setValue = async (label, value) => {
    const field = await page.field(label);
    await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(field)});
      const proto = e instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(e, ${JSON.stringify(value)});
      e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  };
  await page.clickButton("Settings", { label: true });
  await page.clickButton("Tools");
  await page.waitForDialog("Only you choose a program");
  await drawnAs(page, "the note of Settings' Tools", "document.querySelector('dialog[open] .settings-banner')", "info");
  await page.clickButton("Add a tool");
  await setValue("Name", "stand-in");
  await setValue("Program", process.execPath);
  await setValue("Port", "4242");
  await setValue("Arguments", [script, out, "{host}", "{port}", "{name}"].join("\n"));
  await page.clickButton("Save tools");
  await page.waitForDialog("stand-in, yours");
  const toolsFile = join(dirs.personal, "ssh", "tools.toml");
  if (!existsSync(toolsFile) || !readFileSync(toolsFile, "utf8").includes('name = "stand-in"')) {
    throw new Error("Settings' Tools did not write the person's ssh/tools.toml");
  }
  // SSH-188: how to turn on OpenSSH on a Windows server, and the example tool for WinRM.
  await page.waitForDialog("turn on OpenSSH Server on each");
  await page.waitForDialog("enter-pssession.ps1 {host} {port}");
  await page.shot("19-tools-settings");
  await page.clickButton("Close settings", { label: true });
  await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);

  // A server that opens in the tool: no user, no SSH on its target.
  writeFileSync(
    join(dirs.personal, "servers", "tooled.toml"),
    'schema_version = 1\nname = "Smoke tool"\nhost = "tool.example"\n\n[[tools]]\nname = "stand-in"\nopen = true\n',
  );
  const row = await page.mark(
    "the server that opens in a tool, saying which",
    `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith('Smoke tool') && e.querySelector('.badge')?.textContent === 'stand-in')`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(row)}).click()`);
  await driver.pressEnter(await page.mark("the tree", `document.querySelector('[role=tree]')`));
  for (let waited = 0; !existsSync(out) && waited < 15000; waited += 100) await new Promise((done) => setTimeout(done, 100));
  if (!existsSync(out)) throw new Error("Enter on the server did not start its tool");
  const given = JSON.parse(readFileSync(out, "utf8"));
  if (JSON.stringify(given) !== JSON.stringify(["tool.example", "4242", "Smoke tool"])) {
    throw new Error(`the tool was given ${JSON.stringify(given)}`);
  }
  // Instead of a terminal: no tab for it.
  const tabs = await driver.evaluate(`[...document.querySelectorAll('[role=tab]')].filter((e) => e.textContent.includes('Smoke tool')).length`);
  if (tabs !== 0) throw new Error("a server that opens in a tool opened a terminal too");
  log("Enter opened the server in the person's stand-in tool, each value one argument");

  // Its run is listed among the forwards, ended.
  await page.clickButton("Forwards", { label: true });
  await page.waitFor("the tool's run, ended", `[...document.querySelectorAll('#forwards-panel .transfer')].some((e) => e.textContent.includes('tooled in stand-in') && e.textContent.includes('Ended'))`);
  await page.shot("20-tool-ran");
  await page.clickButton("Connections", { label: true });

  // The palette offers the server's tool once something is typed.
  await driver.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
  );
  await page.waitForDialog("Show all commands");
  await driver.typeInto(await page.mark("the palette's field", `document.querySelector('dialog[open] .palette-search')`), "smoke tool");
  await page.waitFor("the palette's entry for the tool", `[...document.querySelectorAll('dialog[open] .palette-item')].some((item) => item.textContent.startsWith('Open Smoke tool in stand-in'))`);
  // Escape, as the dialog hears it.
  await driver.evaluate(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
  await page.waitFor("the palette closed", `!document.querySelector('dialog[open]')`);
}

/** Opens the MCP agents page from the activity bar, in place of the side panel and the
 *  workspace, and shows its `section` (Configuration, Activity or Security). */
async function openMcpPage(page, section) {
  if (!(await driver.evaluate(`!!document.querySelector('#agents-panel')`))) await driver.evaluate(`${MCP_BUTTON}.click()`);
  await page.waitFor(
    "the MCP agents page, the side panel and the workspace gone",
    `!!document.querySelector('#agents-panel.full-page') && !document.querySelector('aside.sidebar') && document.querySelector('main.main')?.hidden === true && ${MCP_BUTTON}.getAttribute('aria-pressed') === 'true'`,
  );
  const segment = await page.mark(
    `the page's ${section}`,
    `[...document.querySelectorAll('#agents-panel .page-sections [role=radio]')].find((b) => b.textContent.trim() === ${JSON.stringify(section)})`,
  );
  await driver.evaluate(`document.querySelector(${JSON.stringify(segment)}).click()`);
  await page.waitFor(`the page's ${section} shown`, `document.querySelector(${JSON.stringify(segment)})?.getAttribute('aria-checked') === 'true'`);
}

/** The activity bar's MCP agents pressed again: the page leaves for the connections and the
 *  workspace, as SpelaionDB's MCP page does. */
async function leaveMcpPage(page) {
  await driver.evaluate(`${MCP_BUTTON}.click()`);
  await page.waitFor(
    "the MCP agents page left for the connections and the workspace",
    `!document.querySelector('#agents-panel') && !!document.querySelector('#connections-panel') && document.querySelector('main.main')?.hidden === false`,
  );
}

/** The steps, in the order a full run takes them (smoke/steps.mjs reads `needs`). */
async function installInClients(page) {
  // Claude Code's file has another server with a token, and Codex's a mistake; Claude Desktop's
  // is not there. All in the test's own folder.
  const token = "smoke-other-servers-token";
  const claude = join(dirs.aiClients, ".claude.json");
  const codex = join(dirs.aiClients, ".codex", "config.toml");
  const before = `{\n  "theme": "dark",\n  "mcpServers": {\n    "other": { "command": "other", "env": { "TOKEN": "${token}" } }\n  }\n}\n`;
  const broken = `model = ${token}\n`;
  mkdirSync(dirname(codex), { recursive: true });
  writeFileSync(claude, before);
  writeFileSync(codex, broken);
  const files = () => readdirSync(dirs.aiClients).sort();
  const row = (name) => `[...document.querySelectorAll('#agents-panel .mcp-client-row')].find((e) => e.getAttribute('aria-label') === ${JSON.stringify(name)})`;
  const waitForRow = (name, text) => page.waitFor(`${name}: ${text}`, `${row(name)}?.innerText.includes(${JSON.stringify(text)}) || undefined`);
  const button = async (name) => {
    const selector = await page.mark(`${name}'s button`, `${row(name)}?.querySelector(':scope > .button')`);
    return { selector, disabled: await driver.evaluate(`document.querySelector(${JSON.stringify(selector)}).disabled`) };
  };

  await openMcpPage(page, "Security");
  await openMcpPage(page, "Configuration");
  await waitForRow("Claude Code", "Not set up");
  await waitForRow("Claude Desktop", "Not set up");
  await waitForRow("Codex", "has a mistake at line 1");
  if (!(await button("Codex")).disabled) throw new Error("a file that does not parse can be written");
  await page.noSecretInPage(token);
  await page.shot("16b-ai-clients");

  // The change is seen; Cancel writes nothing.
  const install = await button("Claude Code");
  await driver.evaluate(`document.querySelector(${JSON.stringify(install.selector)}).click()`);
  const shown = await page.waitForDialog("Set up Claude Code");
  if (!shown.includes('+     "spelaionssh"') || !shown.includes("…")) throw new Error(`the change is not shown: ${shown}`);
  await page.noSecretInPage(token);
  await page.shot("16c-ai-client-change");
  await page.accessible("the change to an AI client's file");
  await page.clickButton("Cancel");
  await page.waitFor("the dialog closed", `!document.querySelector('dialog[open]') || undefined`);
  if (readFileSync(claude, "utf8") !== before || files().length !== 2) throw new Error("Cancel wrote something");

  // A file changed after its change was shown is not written.
  await driver.evaluate(`document.querySelector(${JSON.stringify(install.selector)}).click()`);
  await page.waitForDialog("Set up Claude Code");
  const changed = before.replace("dark", "light");
  writeFileSync(claude, changed);
  await page.clickButton("Write the file");
  await page.waitForDialog("changed since its change was shown");
  if (readFileSync(claude, "utf8") !== changed || files().length !== 2) throw new Error("a change that was not the one shown was written");
  await page.clickButton("Cancel");

  // Written: only our entry is new, the file as it was is kept, and the page says so.
  await driver.evaluate(`document.querySelector(${JSON.stringify(install.selector)}).click()`);
  await page.waitForDialog("Set up Claude Code");
  await page.clickButton("Write the file");
  await page.waitFor("the copy kept, said", `document.querySelector('#agents-panel .mcp-notice')?.innerText.includes('spelaionssh-backup-') || undefined`);
  await page.waitFor("Claude Code set up", `${row("Claude Code")}?.querySelector('.status-chip-success') ? true : undefined`);
  const after = JSON.parse(readFileSync(claude, "utf8"));
  const entry = after.mcpServers.spelaionssh;
  delete after.mcpServers.spelaionssh;
  if (JSON.stringify(after) !== JSON.stringify(JSON.parse(changed))) throw new Error("something besides SpelaionSSH's entry changed");
  const backup = files().find((name) => name.includes("spelaionssh-backup-"));
  if (backup === undefined || readFileSync(join(dirs.aiClients, backup), "utf8") !== changed) throw new Error("the file as it was is not kept");
  if (readFileSync(codex, "utf8") !== broken) throw new Error("another client's file was written");
  await page.waitFor(
    "the page's state",
    `/Set up in 1 AI client|Last call/.test(document.querySelector('#agents-panel .mcp-server-state')?.innerText ?? '') || undefined`,
  );
  await page.noSecretInPage(token);
  await page.shot("16d-ai-client-set-up");

  // What was written starts the server: the app's own program, with no window.
  if (JSON.stringify(entry.args) !== '["mcp"]') throw new Error(`unexpected arguments: ${JSON.stringify(entry.args)}`);
  // `startAgent` ends well only once it has answered; no tool is called, so the audit that the
  // next step counts has nothing of this one.
  const agent = await startAgent({ cli: entry.command, env });
  await agent.close();
}

/** SSH-261: the MCP agents page's Activity. The audit gets 450 calls, appended to the person's
 *  `ssh/state.db` as `spelaionssh mcp` appends them (another program, the app running); the
 *  page's state shows the last call, and the table the calls 200 at a time with Load more,
 *  searched with `%` taken literally and filtered by outcome past a page, each row with its
 *  request, client and message. SSH-301: the first 150 calls have neither a session nor a
 *  duration, as calls recorded before both were kept, and the rest are of two sessions; the
 *  count is of every call the filters keep, and the Sessions open one's calls. What the filters
 *  keep is exported, as CSV with no cell a spreadsheet would run, and as JSON. SSH-317: the log
 *  is cleared, whatever the filters keep; a call that comes while the dialog is open stays, with
 *  the record of the clearing. Pressed again, the activity bar's button leaves the page. */
async function agentsActivity(page) {
  const { DatabaseSync } = await import("node:sqlite");
  const file = join(dirs.personal, "ssh", "state.db");
  for (let waited = 0; !existsSync(file) && waited < 10_000; waited += 100) await new Promise((done) => setTimeout(done, 100));
  const db = new DatabaseSync(file);
  db.exec("PRAGMA busy_timeout = 10000");
  const insert = db.prepare(
    "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome, message, session, duration_ms) VALUES (?, 'smoke-client 1', '', 'changed', 'run_command', ?, ?, ?, ?, ?)",
  );
  const now = Date.now();
  const FORMULA = '=HYPERLINK("http://smoke.invalid","open")';
  const requests = new Map([
    [7, "df -h | grep 100%"],
    [9, FORMULA],
  ]);
  db.exec("BEGIN IMMEDIATE");
  for (let n = 0; n < 450; n += 1) {
    const refused = n % 2 === 0;
    const session = n < 150 ? null : n < 300 ? "smoke-1" : "smoke-2";
    insert.run(
      now - (450 - n) * 60_000,
      requests.get(n) ?? `echo call-${n}`,
      refused ? "refused" : "done",
      refused ? "running commands is not turned on" : "exit 0",
      session,
      session === null ? null : refused ? 0 : 1234,
    );
  }
  db.exec("COMMIT");
  db.close();

  await openMcpPage(page, "Activity");
  await page.waitFor(
    "the page's state: the last call",
    `(() => { const t = document.querySelector('#agents-panel .mcp-server-state')?.innerText ?? ''; return t.startsWith('Last call') && t; })()`,
  );
  const rows = `document.querySelectorAll('#agents-panel .mcp-call').length`;
  const more = `[...document.querySelectorAll('#agents-panel button')].find((b) => b.textContent.trim() === 'Load more' && !b.disabled)`;
  const count = async (what, expected) => {
    await page.waitFor(what, `${rows} === ${expected}`);
  };
  await count("the latest 200 calls", 200);
  const newest = await driver.evaluate(`document.querySelector('#agents-panel .mcp-call')?.innerText ?? ''`);
  if (!newest.includes("Run a command") || !newest.includes("changed") || !newest.includes("Done") || !newest.includes("1.2 sec")) throw new Error(`the newest call reads "${newest}"`);
  const counted = async (expected) => {
    await page.waitFor(`the count "${expected}"`, `document.querySelector('#agents-panel .mcp-count')?.innerText.trim() === ${JSON.stringify(expected)}`);
  };
  await counted("450 events");
  await page.shot("17-agents-activity");
  await page.accessible("the MCP agents page's Activity");
  await driver.evaluate(`${more}.click()`);
  await count("400 calls after Load more", 400);
  await driver.evaluate(`${more}.click()`);
  await count("all 450 calls", 450);
  if (await driver.evaluate(`!!${more}`)) throw new Error("Load more is still offered with every call shown");
  const oldest = await driver.evaluate(`[...document.querySelectorAll('#agents-panel .mcp-call')].at(-1).cells[7].innerText.trim()`);
  if (oldest !== "—") throw new Error(`a call recorded without a duration shows "${oldest}"`);

  // The search goes to the core: `%` is only itself.
  const search = await page.mark("the page's search", `document.querySelector('#agents-panel input[type=search]')`);
  const setSearch = (text) =>
    driver.evaluate(
      `(() => { const e = document.querySelector(${JSON.stringify(search)});
                Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(text)});
                e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`,
    );
  await setSearch("%");
  await page.waitFor("only the call with a %", `${rows} === 1 && document.querySelector('#agents-panel .mcp-call')?.innerText.includes('Done')`);
  await setSearch("call-44");
  // call-44 and call-440 to call-449.
  await count("the calls whose request has call-44", 11);
  await counted("11 events");

  // Exported to where the person says: what the filters keep, every call of it.
  const exported = async (format, name, said) => {
    const target = join(dirs.top, name);
    await page.clickButton(`Export ${format}`);
    await page.waitForDialog(`Export the events as ${format}`);
    await page.fill("File", target);
    await page.clickButton("Export");
    await page.waitFor(`"${said}"`, `!document.querySelector('dialog[open]') && document.querySelector('#agents-panel .mcp-exported')?.innerText.startsWith(${JSON.stringify(said)})`);
    return readFileSync(target, "utf8");
  };
  await setSearch(FORMULA);
  await counted("1 event");
  const csv = (await exported("CSV", "agents.csv", "1 event exported to")).split("\r\n");
  const cell = `,"'=HYPERLINK(""http://smoke.invalid"",""open"")",`;
  if (csv.length !== 3 || !csv[0].startsWith("time,session,client,") || !csv[1].includes(cell)) throw new Error(`the CSV reads ${JSON.stringify(csv)}`);
  await setSearch("");
  await count("the latest 200 again", 200);

  // A filter past a page: 225 calls were refused.
  const outcome = await page.mark("the page's Outcome", `document.querySelector('#agents-panel select[aria-label="Outcome"]')`);
  await driver.evaluate(
    `(() => { const e = document.querySelector(${JSON.stringify(outcome)});
              Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, 'refused');
              e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`,
  );
  await page.waitFor("200 refused calls", `${rows} === 200 && [...document.querySelectorAll('#agents-panel .mcp-call')].every((r) => r.innerText.includes('Refused'))`);
  await driver.evaluate(`${more}.click()`);
  await count("all 225 refused calls", 225);
  await counted("225 events");
  const refusedCalls = JSON.parse(await exported("JSON", "agents.json", "225 events exported to"));
  if (refusedCalls.length !== 225 || refusedCalls.some((call) => call.outcome !== "refused") || refusedCalls[0].request !== "echo call-448" || refusedCalls.at(-1).session !== null) {
    throw new Error(`the JSON has ${refusedCalls.length} calls, the first ${JSON.stringify(refusedCalls[0])}`);
  }

  // A row says the request, the client and the outcome's message.
  await page.waitFor(
    "the newest refused call's request, client and message",
    `(() => { const t = document.querySelector('#agents-panel .mcp-call')?.innerText ?? ''; return t.includes('echo call-448') && t.includes('smoke-client 1') && t.includes('running commands is not turned on') && t; })()`,
  );
  log("the MCP agents page shows the last call and the audit, 200 calls at a time, searched, filtered and exported by the core");

  // The sessions, the one that called last first; one opens its calls, and no other.
  await driver.evaluate(`document.querySelector('#agents-panel [data-value="sessions"]').click()`);
  const sessions = await page.waitFor(
    "the two sessions",
    `(() => { const r = [...document.querySelectorAll('#agents-panel .mcp-session')]; return r.length === 2 && r.map((e) => [e.dataset.session, e.cells[0].innerText.trim(), e.cells[3].innerText.trim()]); })()`,
  );
  const expected = ["smoke-2", "smoke-1"].map((session) => [session, "smoke-client 1", "150 · 75 refused"]);
  if (JSON.stringify(sessions) !== JSON.stringify(expected)) throw new Error(`the sessions read ${JSON.stringify(sessions)}`);
  await page.shot("17-agents-sessions");
  await page.accessible("the MCP agents page's sessions");
  await page.clickButton("Show calls");
  await count("the session's 150 calls", 150);
  await counted("150 events");
  const ofSession = JSON.parse(await exported("JSON", "session.json", "150 events exported to"));
  if (ofSession.length !== 150 || ofSession.some((call) => call.session !== "smoke-2")) throw new Error("the export of a session has other calls");
  await page.clickButton("Show every call");
  await counted("450 events");
  log("the sessions are listed, and one shows and exports its calls alone");

  // Cancel, which has the focus, clears nothing.
  const shown = await page.mark("the page's search again", `document.querySelector('#agents-panel input[type=search]')`);
  await driver.evaluate(
    `(() => { const e = document.querySelector(${JSON.stringify(shown)});
              Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, 'call-44');
              e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`,
  );
  await counted("11 events");
  await page.clickButton("Clear log…");
  const about = await page.waitForDialog("Clear the agents' activity?");
  if (!about.includes("450 recorded calls, from ")) throw new Error(`the dialog reads "${about}"`);
  if ((await driver.evaluate(`document.activeElement?.innerText.trim()`)) !== "Cancel") throw new Error("Cancel does not have the focus");
  await page.shot("17-agents-clear");
  await page.accessible("clearing the agents' activity");
  await page.clickButton("Cancel");
  await page.waitFor("the dialog closed", `!document.querySelector('dialog[open]') || undefined`);
  await counted("11 events");

  await page.clickButton("Clear log…");
  await page.waitForDialog("450 recorded calls, from ");
  const late = new DatabaseSync(file);
  late.exec("PRAGMA busy_timeout = 10000");
  late
    .prepare(
      "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome, message, session, duration_ms) VALUES (?, 'smoke-client 1', '', 'changed', 'run_command', 'echo late', 'done', 'exit 0', 'smoke-2', 5)",
    )
    .run(Date.now());
  late.close();
  await page.clickButton("Clear the log");
  await count("the record of the clearing and the late call", 2);
  await counted("2 events");
  const [record, kept] = await driver.evaluate(`[...document.querySelectorAll('#agents-panel .mcp-call')].map((r) => r.innerText)`);
  if (!record.includes("Log cleared: 450 calls, from ") || !record.includes("the person, in SpelaionSSH")) throw new Error(`the record reads "${record}"`);
  if (!kept.includes("echo late")) throw new Error(`the call that came late reads "${kept}"`);
  await page.shot("17-agents-cleared");

  // Cleared again: only the two records are left, and there is nothing to clear nor a last call.
  await page.clickButton("Clear log…");
  await page.waitForDialog("1 recorded call, of ");
  await page.clickButton("Clear the log");
  await page.waitFor("the two records and no call", `${rows} === 2 && [...document.querySelectorAll('#agents-panel .mcp-call')].every((r) => r.innerText.includes('Log cleared: '))`);
  await page.waitFor(
    "Clear log… with nothing to clear",
    `[...document.querySelectorAll('#agents-panel button')].find((b) => b.textContent.trim() === 'Clear log…')?.disabled || undefined`,
  );
  await page.waitFor("no last call in the page's state", `!/Last call/.test(document.querySelector('#agents-panel .mcp-server-state')?.innerText ?? '') || undefined`);
  log("the log of agents' calls is cleared, and its record and a call that came meanwhile stay");

  // Pressed again, the page leaves for the connections, as the steps after this one expect.
  await leaveMcpPage(page);
}

/** SSH-276, ADR-035 §6: an agent's proposal of connections, which only the person adds. The
 *  switch in the MCP agents page's Security turns proposing on (written to `ssh/agents.toml`);
 *  then `spelaionssh mcp` proposes two batches, and the activity bar's MCP agents marks them and
 *  the page opens on its Activity, which lists them. The review shows a duplicate of the person's own server and, the
 *  destination changed to a folder of theirs whose `_folder.toml` sends a password, that
 *  password inherited; the ticked ones are added there, marked in the tree, with agent access
 *  off; the other proposal is refused. */
async function agentProposals(page) {
  // The person's folder the review is moved to: its `vault` sends a named password.
  mkdirSync(join(dirs.personal, "servers", "agents-dest", "vault"), { recursive: true });
  writeFileSync(join(dirs.personal, "servers", "agents-dest", "vault", "_folder.toml"), 'schema_version = 1\npassword = { secret = "keychain:directory" }\n');

  await openMcpPage(page, "Security");
  const propose = await page.mark(
    "the switch Agents may propose new connections",
    `[...document.querySelectorAll('#agents-panel label.agents-propose')].find((l) => l.textContent.includes('Agents may propose new connections'))?.querySelector('input[type=checkbox]')`,
  );
  if (await driver.evaluate(`document.querySelector(${JSON.stringify(propose)}).checked`)) throw new Error("proposing was on before the person turned it on");
  await driver.evaluate(`document.querySelector(${JSON.stringify(propose)}).click()`);
  await page.waitFor("the switch on", `document.querySelector(${JSON.stringify(propose)})?.checked || undefined`);
  const agentsFile = join(dirs.personal, "ssh", "agents.toml");
  const on = () => existsSync(agentsFile) && /propose_connections = true/.test(readFileSync(agentsFile, "utf8"));
  for (let waited = 0; !on() && waited < 5000; waited += 100) await new Promise((done) => setTimeout(done, 100));
  if (!on()) throw new Error(`the switch did not write propose_connections to ssh/agents.toml: ${readFileSync(agentsFile, "utf8")}`);
  await page.shot("17-agents-propose");
  await leaveMcpPage(page);

  const results = await proposeAsAnAgent({ cli: config.cli, env }, [
    [
      { name: "agent-web-1", host: "10.9.0.1", user: "deploy", env: "dev" },
      { name: "agent-vault", host: "10.9.0.2", user: "deploy", env: "dev", folder: "vault" },
      // The person's `changed`: the same host and port.
      { name: "agent-dup", host: config.alias, port: config.port, user: config.user, env: "dev" },
    ],
    [{ name: "agent-other", host: "10.9.0.9", user: "deploy", env: "dev" }],
  ]);
  if (results[0].proposed !== 3 || results[1].proposed !== 1) throw new Error(`proposed: ${JSON.stringify(results)}`);
  if (existsSync(join(dirs.personal, "servers", "from-agents"))) throw new Error("a proposal wrote a file");

  // The activity bar marks them, and the page opens on its Activity, which lists them.
  const button = MCP_BUTTON;
  await page.waitFor(
    "the activity bar's MCP agents marked with two proposals",
    `${button}?.querySelector('.activity-count')?.textContent.trim() === '2' && ${button}.getAttribute('aria-label').includes('proposals waiting: 2')`,
  );
  await driver.evaluate(`${button}.click()`);
  const first = await page.mark(
    "the proposal of three connections in the MCP agents page's Activity",
    `[...document.querySelectorAll('#agents-panel .agents-proposal button')].find((b) => b.getAttribute('aria-label') === 'Review the connections smoke-agent 1 proposed (3)')`,
  );
  await page.waitFor("both proposals listed", `document.querySelectorAll('#agents-panel .agents-proposal').length === 2`);
  await page.shot("17-agents-proposals");
  await page.accessible("the MCP agents page with proposals");

  // The review: the duplicate is flagged and not ticked.
  await driver.evaluate(`document.querySelector(${JSON.stringify(first)}).click()`);
  await page.waitForDialog("Review proposed connections");
  await page.waitFor("three connections in the review", `document.querySelectorAll('dialog[open] .proposal-row').length === 3`);
  const row = (name) => `[...document.querySelectorAll('dialog[open] .proposal-row')].find((r) => r.querySelector('.proposal-name')?.textContent.trim() === ${JSON.stringify(name)})`;
  const box = (name) => `${row(name)}?.querySelector('input[type=checkbox]')`;
  await page.waitFor(
    "the duplicate of changed, flagged and left unticked",
    `${row("agent-dup")}?.innerText.includes('The same host and port as changed') && ${box("agent-dup")}.checked === false && ${box("agent-web-1")}.checked === true &&
      ${row("agent-web-1")}.innerText.includes('deploy@10.9.0.1:22')`,
  );
  await page.waitForDialog("Connections with the same host and port as one of yours: 1");

  // Moved to the person's folder: the vault's inherited password is flagged too.
  await page.fill("Destination folder", "agents-dest");
  await page.waitFor(
    "the inherited password, flagged on the vault's connection and at the top",
    `(() => { const t = document.querySelector('dialog[open]')?.innerText ?? '';
              return t.includes('Connections that would send the password keychain:directory: 1') &&
                ${row("agent-vault")}?.innerText.includes('Would send the password keychain:directory, set in servers/agents-dest/vault/_folder.toml') &&
                ${box("agent-vault")}.checked === false && t; })()`,
  );
  await page.shot("17-agents-review");
  await page.accessible("the review of a proposal");
  await page.clickButton("Add the ticked (1)");
  await page.waitForDialog("Connections added under agents-dest: 1.");
  await page.clickButton("Close");
  await page.waitFor("the review closed", `!document.querySelector('dialog[open]')`);
  if (!existsSync(join(dirs.personal, "servers", "agents-dest", "agent-web-1.toml"))) throw new Error("agent-web-1 was not written under agents-dest");
  if (existsSync(join(dirs.personal, "servers", "agents-dest", "agent-dup.toml"))) throw new Error("the unticked duplicate was written");
  if (readFileSync(agentsFile, "utf8").includes("agent-web-1")) throw new Error("an added connection got agent access");

  // The other proposal is refused.
  await page.waitFor("one proposal left", `document.querySelectorAll('#agents-panel .agents-proposal').length === 1`);
  await driver.evaluate(`document.querySelector('#agents-panel .agents-proposal button').click()`);
  await page.waitForDialog("agent-other");
  await page.clickButton("Refuse");
  await page.waitFor("no proposal left, the mark gone", `!document.querySelector('dialog[open]') && !document.querySelector('#agents-panel .agents-proposal') && !${button}.querySelector('.activity-count')`);
  log("an agent's proposal is reviewed: the duplicate and the inherited password flagged, the destination moved, the ticked added, the other refused");

  // In the tree, with the mark.
  await page.clickButton("Connections", { label: true });
  await page.waitFor("the connections", `!!document.querySelector('#connections-panel')`);
  const folder = await page.mark(
    "the folder agents-dest in the tree",
    `[...document.querySelectorAll('#connections-panel .tree-folder')].find((r) => r.querySelector('.connection-name')?.textContent.trim() === 'agents-dest')`,
  );
  if ((await driver.evaluate(`document.querySelector(${JSON.stringify(folder)}).getAttribute('aria-expanded')`)) !== "true") {
    await driver.evaluate(`document.querySelector(${JSON.stringify(folder)}).click()`);
  }
  await page.waitFor(
    "agent-web-1 in the tree, marked as added from a proposal, and the person's own server not",
    `(() => { const rows = [...document.querySelectorAll('#connections-panel [role=treeitem]')];
              const added = rows.find((r) => r.querySelector('.connection-name')?.textContent.trim() === 'agent-web-1');
              const own = rows.find((r) => r.querySelector('.connection-name')?.textContent.trim() === 'Smoke changed');
              return added?.querySelector('.connection-mark')?.getAttribute('title') === "Added from an agent's proposal" && !!own && !own.querySelector('.connection-mark'); })()`,
  );
  await page.shot("17-agents-proposal-mark");
  // The folder closed again, as the steps after this one found the tree.
  await driver.evaluate(`document.querySelector(${JSON.stringify(folder)}).click()`);
  await page.waitFor("agents-dest closed", `document.querySelector(${JSON.stringify(folder)})?.getAttribute('aria-expanded') === 'false'`);
}

/** SSH-353, MCP-8: on a guarded server, turning agents on and turning off the person's approval of
 *  each call are each asked about twice, as what they are, in English and in Spanish. The Production
 *  server is its own, taken away at the end with its access, as other steps move the others. Then
 *  two boxes clicked at once ([`quickClicks`], SSH-368). */
async function guardedQuestions(page) {
  const file = (id) => join(dirs.personal, "servers", `${id}.toml`);
  const server = (name, env) => `schema_version = 1\nname = "${name}"\nhost = "${config.host}"\nport = ${config.port}\nuser = "${config.user}"\nauth = ["password"]\n${env}`;
  writeFileSync(file("agent-lab"), server("Smoke lab", ""));
  writeFileSync(file("agent-guarded"), server("Smoke guarded", 'env = "prod"\n'));
  const inTree = (name) => `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('${name}'))`;
  await page.waitFor("the step's two servers in the tree", `${inTree("Smoke guarded")} && ${inTree("Smoke lab")}`);
  const agentsFile = join(dirs.personal, "ssh", "agents.toml");
  const row = `[...document.querySelectorAll('#agents-panel input[type=checkbox]')]`;
  const press = (label) => page.act(`the box ${label}`, `${row}.find((e) => e.getAttribute('aria-label') === ${JSON.stringify(label)})`, `(e) => e.click()`);
  const shows = (label, on) => page.waitFor(`${label} ${on ? "ticked" : "unticked"}`, `${row}.find((e) => e.getAttribute('aria-label') === ${JSON.stringify(label)})?.checked === ${on} || undefined`);
  const closed = () => page.waitFor("the question closed", `!document.querySelector('dialog[open]')`);
  /** Both dialogs, by their words, each with a picture; then goes on, or cancels. */
  const twice = async (name, [title, ...first], [button, ...second], next, goesOn) => {
    for (const text of [title, ...first]) await page.waitForDialog(text);
    await page.shot(`17-guarded-${name}-first`);
    await page.accessible(`${name}, asked once`);
    await page.clickButton(next);
    for (const text of [button, ...second]) await page.waitForDialog(text);
    await page.shot(`17-guarded-${name}-second`);
    await page.clickButton(goesOn ? button : next === "Continuar" ? "Cancelar" : "Cancel");
    await closed();
  };

  await openMcpPage(page, "Security");
  await page.waitFor("agent-guarded on the page", `document.querySelector('#agents-panel')?.innerText.includes('agent-guarded') || undefined`);
  const [run, approve] = ["Run commands on agent-guarded", "Approve each in the app on agent-guarded"];
  // With nothing on, no list is left empty.
  await press(approve);
  await shows(approve, true);
  await press(approve);
  await twice("approval-off-nothing-on", ["Turn off your approval on a guarded server?", "Agents may do nothing there now"], ["Turn off approval", "They may do nothing there now."], "Continue", false);
  await shows(approve, true);

  await press(run);
  await twice("agents-on", ["Turn agents on for a guarded server?", "Agents would be able to: Run commands."], ["Turn on for agents", "with everything its account may do: Run commands. Turn it on?"], "Continue", true);
  await shows(run, true);
  await press(approve);
  await twice(
    "approval-off",
    ["Turn off your approval on a guarded server?", "Agents already have access there: Run commands.", "will then run without your approval in the app."],
    ["Turn off approval", "Agents will no longer wait for your approval on agent-guarded (Production). What they may do there: Run commands. Turn approval off?"],
    "Continue",
    false,
  );
  await shows(approve, true);

  // While every write is asked about, turning this one off changes nothing yet (SSH-375).
  const everyWrite = async (on) => {
    const EVERY = `document.querySelector('#agents-panel .agents-every-write input')`;
    await page.act("asking before every write", EVERY, `(e) => e.click()`);
    await page.waitFor(`asking before every write ${on ? "on" : "off"}`, `${EVERY}?.checked === ${on} || undefined`);
  };
  await everyWrite(true);
  await press(approve);
  await twice(
    "approval-off-still-asked",
    ["Turn off your approval on a guarded server?", "still wait for your approval in the app. With both off, they will run without it."],
    ["Turn off approval", "Agents will still wait for your approval on agent-guarded (Production), but only while “Ask me before every agent's write” is on."],
    "Continue",
    false,
  );
  await shows(approve, true);

  await saveSettings({ language: "es" });
  const aprobar = "Aprobar cada una en la app en agent-guarded";
  await shows(aprobar, true);
  await press(aprobar);
  await twice(
    "approval-off-still-asked-es",
    ["¿Desactivar tu aprobación en un servidor protegido?", "seguirán esperando tu aprobación en la app. Con las dos opciones desactivadas, se ejecutarán sin ella."],
    ["Desactivar la aprobación", "Los agentes seguirán esperando tu aprobación en agent-guarded (Producción), pero solo mientras «Pedirme permiso antes de cada escritura de un agente» esté activado."],
    "Continuar",
    false,
  );
  await everyWrite(false);
  await press(aprobar);
  await twice(
    "approval-off-es",
    ["¿Desactivar tu aprobación en un servidor protegido?", "Los agentes ya tienen acceso ahí: Ejecutar comandos."],
    ["Desactivar la aprobación", "Los agentes dejarán de esperar tu aprobación en agent-guarded (Producción). Lo que pueden hacer ahí: Ejecutar comandos. ¿Desactivar la aprobación?"],
    "Continuar",
    true,
  );
  await shows(aprobar, false);
  await press("Leer archivos en agent-guarded");
  await twice(
    "agents-on-es",
    ["¿Activar los agentes en un servidor protegido?"],
    ["Activar para los agentes", "Lo que los agentes podrán hacer en agent-guarded (Producción), con todo lo que pueda hacer su cuenta: Ejecutar comandos, Leer archivos. ¿Activarlo?"],
    "Continuar",
    true,
  );
  // Seen before the next change: a box sends the whole row as the page has it.
  await shows("Leer archivos en agent-guarded", true);
  await saveSettings({ language: "en" });
  for (const on of [run, "Read files on agent-guarded"]) {
    await shows(on, true);
    await press(on);
    await shows(on, false);
  }
  for (let waited = 0; /agent-(guarded|lab)/.test(readFileSync(agentsFile, "utf8")); waited += 100) {
    if (waited > 5000) throw new Error(`the access given in this step is still in ssh/agents.toml: ${readFileSync(agentsFile, "utf8")}`);
    await new Promise((done) => setTimeout(done, 100));
  }
  await quickClicks(page, { press, shows, closed, written: () => readFileSync(agentsFile, "utf8") });
  await leaveMcpPage(page);
  for (const id of ["agent-lab", "agent-guarded"]) rmSync(file(id), { force: true });
  await page.waitFor("the step's two servers gone from the tree", `!(${inTree("Smoke guarded")}) && !(${inTree("Smoke lab")})`);
  log("on a guarded server, turning agents on and turning the person's approval off are asked twice, each in its own words, in English and Spanish");
}

/** SSH-368: "Approve each in the app" and another box clicked in the same instant, before the page
 *  has read either back, are both kept: on a server that asks nothing, and on a guarded one where
 *  the other box is confirmed twice, which confirms that box alone. Both are left off. */
async function quickClicks(page, { press, shows, closed, written }) {
  const confirmTwice = async (question, button) => {
    await page.waitForDialog(question);
    await page.clickButton("Continue");
    await page.waitForDialog(button);
    await page.clickButton(button);
    await closed();
  };
  for (const [id, guarded] of [["agent-lab", false], ["agent-guarded", true]]) {
    const [approve, run] = [`Approve each in the app on ${id}`, `Run commands on ${id}`];
    await driver.evaluate(
      `${JSON.stringify([approve, run])}.map((label) => [...document.querySelectorAll('#agents-panel input[type=checkbox]')].find((e) => e.getAttribute('aria-label') === label)).forEach((e) => e.click())`,
    );
    if (guarded) await confirmTwice("Turn agents on for a guarded server?", "Turn on for agents");
    await shows(run, true);
    await shows(approve, true);
    const entry = written().split("[[access]]").find((e) => e.includes(`server = "${id}"`)) ?? "";
    if (!entry.includes("approve_in_app = true") || !entry.includes("run_commands = true")) throw new Error(`two boxes of ${id} clicked at once were not both kept: ${written()}`);
    await press(run);
    await shows(run, false);
    await press(approve);
    if (guarded) await confirmTwice("Turn off your approval on a guarded server?", "Turn off approval");
    await shows(approve, false);
  }
  log("two boxes of a server clicked at once are both kept, on a guarded server and on one that is not");
}

/** SSH-428: on Windows, whose installer closes the agents' servers, what an agent runs is among what
 *  an update would cut; elsewhere it goes on, and is not. And the app took away, as it started, the
 *  mark of an installer, which keeps agents out until it does. */
async function agentsWorkIsAskedAbout() {
  if (windows && existsSync(join(dirs.personal, "ssh", "agents-installer"))) throw new Error("the mark of an update's installer is still there");
  const underWay = () => driver.evaluate(`window.__TAURI_INTERNALS__.invoke('work_under_way').then((work) => work.map((item) => item.kind))`);
  const { running, ended } = await agentsWorkSeen({ app: config.app, env, personal: dirs.personal, underWay });
  if (running !== windows) throw new Error(`what an agent runs is ${running ? "" : "not "}said to be cut by an update`);
  if (ended) throw new Error("what an agent ran is said to be under way once it ended");
  log(windows ? "an agent's command is among what an update would cut" : "an agent's command is not said to be cut by an update, which leaves it alone here");
}

/** SSH-217, ADR-034: a server whose agents' commands the person approves in the app. Its run
 *  commands and Approve each in the app are ticked in the MCP agents page's Security; a command an agent
 *  sends through `spelaionssh mcp` then waits for the card, which shows exactly that command,
 *  takes no focus and has no default button. Approved, it runs and the agent gets its output;
 *  refused, the agent is told and nothing runs. `spelaionssh mcp` asks nothing, so the server
 *  needs a login kept for it: the follow login's key without a passphrase where testing/docker
 *  gave one, else (the Windows runner's own OpenSSH) the smoke's user with its password kept in
 *  the system's keychain as a named secret, given once in the app and removed at the end. The
 *  server goes at the end with its access, as other steps count the tree's rows. */
async function approveInApp(page) {
  const server = join(dirs.personal, "servers", "agent-approve.toml");
  const byKey = existsSync(config.followKey);
  writeFileSync(
    server,
    `schema_version = 1\nname = "Smoke approve"\nhost = "${config.host}"\nport = ${config.port}\n` +
      (byKey
        ? `user = "${config.followUser}"\nauth = ["key"]\nidentity_file = '${config.followKey}'\n`
        : `user = "${config.user}"\nauth = ["password"]\npassword = { secret = "keychain:smoke-approve" }\n`),
  );
  const agentsFile = join(dirs.personal, "ssh", "agents.toml");
  const box = (label) =>
    page.mark(
      `the box ${label}`,
      `[...document.querySelectorAll('#agents-panel input[type=checkbox]')].find((e) => e.getAttribute('aria-label') === ${JSON.stringify(label)})`,
    );
  const tick = async (label, on) => {
    const found = await box(label);
    if ((await driver.evaluate(`document.querySelector(${JSON.stringify(found)}).checked`)) !== on) {
      await driver.evaluate(`document.querySelector(${JSON.stringify(found)}).click()`);
    }
    await page.waitFor(`${label} ${on ? "ticked" : "unticked"}`, `document.querySelector(${JSON.stringify(found)})?.checked === ${on} || undefined`);
  };
  const written = async (what, test) => {
    for (let waited = 0; !test(existsSync(agentsFile) ? readFileSync(agentsFile, "utf8") : ""); waited += 100) {
      if (waited > 5000) throw new Error(`${what} was not written to ssh/agents.toml: ${readFileSync(agentsFile, "utf8")}`);
      await new Promise((done) => setTimeout(done, 100));
    }
  };
  const turnOff = async () => {
    await openMcpPage(page, "Security");
    await tick("Approve each in the app on agent-approve", false);
    await tick("Run commands on agent-approve", false);
    await written("turning the server's access off", (text) => !text.includes("agent-approve"));
    await leaveMcpPage(page);
    if (kept) {
      await page.clickButton("Settings", { label: true });
      await page.clickButton("Variables and secrets");
      await page.waitForDialog("Kept");
      const remove = await page.mark(
        "the named secret smoke-approve's Remove",
        `[...document.querySelectorAll('dialog[open] .field')].find((f) => f.querySelector('label')?.textContent.startsWith('smoke-approve') && f.textContent.includes('Kept'))?.querySelectorAll('button')[1]`,
      );
      await driver.evaluate(`document.querySelector(${JSON.stringify(remove)}).click()`);
      await page.waitFor(
        "the named secret smoke-approve removed",
        `[...document.querySelectorAll('dialog[open] .field')].find((f) => f.querySelector('label')?.textContent.startsWith('smoke-approve'))?.textContent.includes('Not given') || undefined`,
      );
      await page.clickButton("Close settings", { label: true });
    }
  };
  let agent = null;
  let kept = false;
  try {
    await page.waitFor("Smoke approve in the tree", `[...document.querySelectorAll('[role=treeitem]')].some((e) => e.textContent.startsWith('Smoke approve'))`);
    if (!byKey) {
      // The password is given once in the app, which keeps it in the keychain for the agent.
      await page.open("Smoke approve");
      await page.waitForDialog("Values for Smoke approve");
      const field = await page.mark(
        "the named secret's field",
        `document.querySelector('dialog[open] input[type=password]')`,
      );
      await driver.typeInto(field, config.password);
      await page.clickButton("Save and connect");
      kept = true;
      await page.waitFor(
        "the password saved",
        `!document.querySelector('dialog[open]')?.innerText.startsWith('Values for') ||
         document.querySelector('dialog[open] .dialog-error')?.innerText`,
      ).then((done) => {
        if (typeof done === "string") throw new Error(`the password was not saved: ${done}`);
      });
      const reached = await reachedOne(page);
      if (reached !== "connected") throw new Error(`Smoke approve reached "${reached}", not "connected"`);
      await page.noSecretInPage(config.password);
      await page.closeTab("Smoke approve", { asks: true });
    }

    await openMcpPage(page, "Security");
    await page.waitFor("agent-approve on the page", `document.querySelector('#agents-panel')?.innerText.includes('agent-approve') || undefined`);
    await tick("Run commands on agent-approve", true);
    await tick("Approve each in the app on agent-approve", true);
    await written("approving each in the app", (text) => /server = "agent-approve"[\s\S]*run_commands = true[\s\S]*approve_in_app = true/.test(text));
    await page.shot("17-agents-approve-in-app");
    await leaveMcpPage(page);

    agent = await startAgent({ cli: config.cli, env });
    const card = `document.querySelector('.approval-card')`;
    const asked = async (command) => {
      await page.waitFor(
        `the card asking to run ${command}`,
        `(() => { const c = ${card}; return !!c && c.querySelector('.approval-code')?.textContent === ${JSON.stringify(command)} && c.innerText.includes('Smoke approve') && c.innerText.includes('smoke-agent 1'); })()`,
      );
      // It takes no focus and has no default button: Enter typed elsewhere never answers it.
      const focused = await driver.evaluate(`!!document.activeElement?.closest('.approval-card')`);
      if (focused) throw new Error("the approval card took the focus");
      const primary = await driver.evaluate(`!!${card}.querySelector('.button-primary, [autofocus], [data-autofocus]')`);
      if (primary) throw new Error("the approval card has a default button");
    };
    const answer = async (button) => {
      await driver.evaluate(`[...${card}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${JSON.stringify(button)}).click()`);
      await page.waitFor("the card gone", `!document.querySelector('.approval-card')`);
    };

    const approved = agent.call("run_command", { connection: "agent-approve", command: SHELL.approved }, 150_000);
    await asked(SHELL.approved);
    await page.shot("17-agents-approval");
    await page.accessible("an agent's command waiting for approval");
    await answer("Approve");
    const ran = await approved;
    if (ran.isError || !ran.text.includes("approved-42")) throw new Error(`the approved command did not run: ${ran.text}`);

    const refused = agent.call("run_command", { connection: "agent-approve", command: SHELL.refused }, 150_000);
    await asked(SHELL.refused);
    await answer("Refuse");
    const notRun = await refused;
    if (!notRun.isError || !notRun.text.includes("the person refused it") || notRun.text.includes("refused-42")) {
      throw new Error(`the refused command was not refused: ${notRun.text}`);
    }
    log(`an agent's command waits for the person's approval in the app (${byKey ? "a key" : "a password in the keychain"}): approved it runs, refused it does not`);

    await approveOverDialogs(page, agent);
    await everyAgent(page, { agent, asked, answer, tick, written });
  } finally {
    if (agent !== null) await agent.close();
    await turnOff();
    rmSync(server, { force: true });
  }
}

/** SSH-351: a call waiting for approval is answered whatever dialog is open, by click and by
 *  keyboard, and by no key meant for something else (ADR-034). The first call waits while Enter,
 *  Space and Escape are typed in a terminal and in a dialog's field, while dialogs open and close,
 *  and with one dialog over another: its card stays the same one, seen and never focused. It is
 *  approved by a click with Settings open. The second arrives with Settings open, and is reached
 *  with Ctrl+F6 and approved with Tab and Enter. */
async function approveOverDialogs(page, agent) {
  const card = `document.querySelector('.approval-card')`;
  const inCard = `!!document.activeElement?.closest('.approval-card')`;
  const ask = async () => {
    const result = agent.call("run_command", { connection: "agent-approve", command: SHELL.approved }, 150_000);
    await page.waitFor("the call's card", `${card} && (window.smokeCard = ${card}, true)`);
    // In an object: a promise returned as it is would be waited for here, unanswered.
    return { result };
  };
  const ran = async (call, how) => {
    const result = await call.result;
    if (result.isError || !result.text.includes("approved-42")) throw new Error(`the command approved ${how} did not run: ${result.text}`);
  };
  // An answered card goes at once, so the same one still there is a call nobody answered.
  const stillWaits = async (after) => {
    if (!(await driver.evaluate(`window.smokeCard.isConnected && ${card} === window.smokeCard`))) throw new Error(`${after}, the call was answered or its card drawn again`);
    if (await driver.evaluate(inCard)) throw new Error(`${after}, the card has the focus`);
  };
  // The button of the card that a click there would press: what a modal dialog makes inert, or
  // covers, is never what the page finds under the pointer.
  const underThePointer = (button) => `(() => {
    const b = [...${card}.querySelectorAll('button')].find((e) => e.textContent.trim() === ${JSON.stringify(button)});
    const r = b.getBoundingClientRect();
    return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === b ? b : null; })()`;
  const answerable = (where) => page.waitFor(`the call's buttons under the pointer ${where}`, `!!${underThePointer("Approve")} && !!${underThePointer("Refuse")}`);
  const focused = () => page.mark("the focused element", "document.activeElement !== document.body ? document.activeElement : null");
  const region = async (shift) => driver.pressKey(await focused(), "F6", { ctrl: true, shift });
  const toTheCard = async (most) => {
    for (let pressed = 1; pressed <= most; pressed++) {
      await region(false);
      if (await driver.evaluate(inCard)) return pressed;
    }
    throw new Error(`Ctrl+F6 pressed ${most} times did not reach the call waiting`);
  };
  const typeKeys = async (selector) => {
    await driver.pressEnter(selector);
    await driver.pressCharacter(selector, " ");
  };
  const noDialog = () => page.waitFor("no dialog", `!document.querySelector('dialog[open]')`);
  // SSH-375: the card covers nothing of the dialog in front: every button and field of it, once
  // scrolled to, is what a click there would press; at 600 × 400 too, as a window at 150% is.
  const COVERED = `(() => {
    const dialog = [...document.querySelectorAll('dialog[open]')].at(-1);
    return [...dialog.querySelectorAll('button, input, select, textarea, a[href]')]
      .filter((e) => !e.closest('.approvals') && !e.disabled && e.getClientRects().length > 0)
      .filter((e) => {
        e.scrollIntoView({ block: 'nearest' });
        const r = e.getBoundingClientRect();
        const there = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return !there || !(e.contains(there) || there.contains(e) || [...(e.labels ?? [])].some((l) => l.contains(there)));
      })
      .map((e) => (e.getAttribute('aria-label') || e.textContent || e.id).trim());
  })()`;
  const coversNothing = async (what, picture) => {
    const check = async (size) => {
      // Once the dialog has made room, which takes a frame.
      let covered = [];
      for (let waited = 0; waited < 3000; waited += 100) {
        covered = await driver.evaluate(COVERED);
        if (covered.length === 0) return;
        await new Promise((done) => setTimeout(done, 100));
      }
      throw new Error(`the call waiting covers these of ${what}, ${size}: ${covered.join(", ")}`);
    };
    await check("in the window as it is");
    if (!(await driver.viewport({ width: 600, height: 400 }))) return log(`${what} at 600 × 400: not checked, this driver has no viewport of its own`);
    await page.waitFor("a page of 600 × 400", `innerWidth === 600 && innerHeight === 400`);
    await check("at 600 × 400");
    if (!(await driver.evaluate(`!!${underThePointer("Approve")} && !!${underThePointer("Refuse")}`))) throw new Error(`the call's buttons are not in sight over ${what} at 600 × 400`);
    await page.shot(picture);
    // By keyboard: what gets the focus is not under the footer bar, nor under the card.
    const hidden = [];
    for (let i = 0; i < 40; i++) {
      await driver.pressKey(await focused(), "Tab");
      const at = await driver.evaluate(`(() => {
        const e = document.activeElement; const r = e.getBoundingClientRect();
        const there = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { card: !!e.closest('.approval-card'), hidden: e !== document.body && !e.contains(there) && !there?.contains(e), says: (e.getAttribute('aria-label') || e.textContent || e.id).trim() };
      })()`);
      if (at.card) break;
      if (at.hidden) hidden.push(at.says);
    }
    if (hidden.length > 0) throw new Error(`the focus went out of sight in ${what} at 600 × 400: ${hidden.join(", ")}`);
    await driver.viewport(null);
    await page.waitFor("the window's own size again", `innerWidth !== 600`);
    await driver.evaluate(`(([...document.querySelectorAll('dialog[open]')].at(-1).querySelector('input, button')).focus(), true)`);
  };

  const mounted = await driver.evaluate(`(() => { window.smokeCards = document.querySelector('.approvals'); return window.smokeCards?.getAttribute('aria-live') === 'polite' && window.smokeCards.childElementCount === 0; })()`);
  if (!mounted) throw new Error("the cards' live region is not in the page before a call waits");

  // In a terminal.
  await page.open("Smoke approve");
  const reached = await reachedOne(page);
  if (reached !== "connected") throw new Error(`Smoke approve reached "${reached}", not "connected"`);
  const terminal = await page.mark("the terminal's input", `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`);
  await driver.evaluate(`(window.smokeTerminal = document.querySelector(${JSON.stringify(terminal)}), window.smokeTerminal.focus(), true)`);
  const first = await askWhile(ask, () => driver.evaluate(`document.activeElement === window.smokeTerminal`), "a call that arrived took the focus from the terminal");
  if (!(await driver.evaluate(`window.smokeCard.parentNode === window.smokeCards`))) throw new Error("the card is not in the live region that was there before it");
  await typeKeys(terminal);
  await driver.pressKey(terminal, "Escape");
  await stillWaits("after Enter, Space and Escape in a terminal");
  const presses = await toTheCard(9);
  for (let i = 0; i < presses; i++) await region(true);
  if (!(await driver.evaluate(`document.activeElement === window.smokeTerminal`))) throw new Error("Ctrl+Shift+F6 from the card did not go back to the terminal");

  // In a dialog's field: what was typed stays, and Escape closes the dialog and answers nothing.
  await page.clickButton("New connection…", { label: true });
  await page.waitFor("the connection dialog", `!!document.querySelector('dialog[open]')`);
  await answerable("over the connection editor");
  await stillWaits("after a dialog opened");
  await coversNothing("the connection editor", "17-agents-approval-small-editor");
  await stillWaits("after the editor made room for it");
  await page.fill("Name", "typed meanwhile");
  await typeKeys(await page.field("Name"));
  await stillWaits("after Enter and Space in a dialog's field");
  const typed = await driver.evaluate(`document.querySelector(${JSON.stringify(await page.field("Name"))}).value`);
  if (typed.trim() !== "typed meanwhile") throw new Error(`the dialog's field lost what was typed: "${typed}"`);
  await driver.pressKey(await page.field("Name"), "Escape");
  await noDialog();
  await stillWaits("after Escape in a dialog");
  await answerable("once the dialog closed");

  // A dialog opened from a card does not give the focus back to it: an Enter still held would
  // answer the call.
  await driver.evaluate(`(window.smokeTerminal.focus(), true)`);
  await toTheCard(9);
  await driver.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`);
  await page.waitForDialog("Show all commands");
  await answerable("over the palette");
  await stillWaits("after the palette opened");
  await driver.pressKey(await focused(), "Escape");
  await noDialog();
  await stillWaits("after the palette closed");

  // One dialog over another, then a click with Settings open.
  await page.clickButton("Settings", { label: true });
  await page.clickButton("Keys and agents");
  await driver.evaluate(`(window.smokeSettings = document.querySelector('dialog[open]'), true)`);
  await page.clickButton("Generate a key…");
  await page.waitFor("the generate dialog over Settings", `document.querySelectorAll('dialog[open]').length === 2`);
  await answerable("over two dialogs");
  await stillWaits("after a second dialog opened");
  await coversNothing("the generate dialog", "17-agents-approval-small-generate");
  // The keys that close a tab close Settings, never from a dialog in front of it (SSH-375).
  await driver.evaluate(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true, cancelable: true })), true)`);
  const both = await driver.evaluate(`new Promise((done) => setTimeout(() => done(document.querySelectorAll('dialog[open]').length), 300))`);
  if (both !== 2) throw new Error(`Ctrl+W in a dialog opened from Settings left ${both} dialogs open, not both`);
  await driver.pressCharacter(await focused(), " ");
  await stillWaits("after Space in the second dialog");
  await driver.pressKey(await focused(), "Escape");
  await page.waitFor("the second dialog closed", `document.querySelectorAll('dialog[open]').length < 2`);
  // Only the dialog in front (SSH-367): Settings is the one still there, not opened again.
  if (!(await driver.evaluate(`window.smokeSettings.open && window.smokeSettings.isConnected`))) throw new Error("Escape in a dialog opened from Settings closed Settings too");
  await stillWaits("after the second dialog closed");
  await answerable("over Settings");
  await coversNothing("Settings", "17-agents-approval-small-settings");
  await page.shot("17-agents-approval-over-settings");
  await page.accessible("a call waiting over Settings");
  await driver.evaluate(`(${underThePointer("Approve")}.click(), true)`);
  await page.waitFor("the card gone", `!${card}`);
  await ran(first, "by click with Settings open");

  // By keyboard with Settings open, from the category that has the focus and back to it.
  await page.clickButton("Appearance");
  await driver.evaluate(`(window.smokeField = document.querySelector('dialog[open] [role=tab][aria-selected=true]'), window.smokeField.focus(), true)`);
  const second = await askWhile(ask, () => driver.evaluate(`document.activeElement === window.smokeField`), "a call that arrived took the focus from Settings");
  await typeKeys(await focused());
  await stillWaits("after Enter and Space in Settings");
  await toTheCard(1);
  await region(true);
  if (!(await driver.evaluate(`document.activeElement === window.smokeField`))) throw new Error("Ctrl+Shift+F6 from the card did not go back to where the focus was in Settings");
  await toTheCard(1);
  for (let i = 0; i < 6 && (await driver.evaluate(`document.activeElement?.textContent.trim()`)) !== "Approve"; i++) await driver.pressKey(await focused(), "Tab");
  await driver.pressEnter(await page.mark("Approve, focused", `document.activeElement?.closest('.approval-card') && document.activeElement.textContent.trim() === 'Approve' && document.activeElement`));
  await page.waitFor("the card gone", `!${card}`);
  await ran(second, "by keyboard with Settings open");
  await page.clickButton("Close settings", { label: true });
  await noDialog();
  await page.closeTab("Smoke approve", { asks: true });
  log(`a call waiting is answered with Settings open, by click and by keyboard, ${presses} regions after the terminal; Enter, Space and Escape in a terminal and in dialogs answered none`);
}

/** Asks with `ask`, and fails with `otherwise` unless `holds` once its card is there. */
async function askWhile(ask, holds, otherwise) {
  const asked = await ask();
  if (!(await holds())) throw new Error(otherwise);
  return asked;
}

/** SSH-318, ADR-039: what holds for every agent, at the top of the page's Security, with an agent
 *  and its server at hand. Read-only turned on asks nothing and refuses the agent's command with
 *  no card; turned off, it says first what comes back. Asking before every write asks where the
 *  server's own box is off, for as long as the page says, and the card counts it down. The card's
 *  third button refuses the call and turns read-only on, which an open page shows. Both are left
 *  off at the end, and the wait and the notice as they were. */
async function everyAgent(page, { agent, asked, answer, tick, written }) {
  const input = (name) => `document.querySelector('#agents-panel .${name} input')`;
  const set = async (name, on) => {
    const found = await page.mark(`the switch ${name}`, input(name));
    if ((await driver.evaluate(`${input(name)}.checked`)) !== on) await driver.evaluate(`document.querySelector(${JSON.stringify(found)}).click()`);
  };
  const shows = (name, on) => page.waitFor(`${name} ${on ? "on" : "off"} on the page`, `${input(name)}?.checked === ${on} || undefined`);
  const waitSeconds = async (seconds) => {
    const field = await page.mark("Wait for an answer", input("settings-number"));
    await driver.evaluate(
      `(() => { const e = document.querySelector(${JSON.stringify(field)});
                Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, '');
                e.dispatchEvent(new Event('input', { bubbles: true })); })()`,
    );
    await driver.typeInto(field, seconds);
    await driver.pressEnter(field);
  };
  const run = () => agent.call("run_command", { connection: "agent-approve", command: SHELL.refused }, 150_000);
  const refusedAsReadOnly = async (what) => {
    const result = await run();
    if (!result.isError || !result.text.includes("the person made every agent read-only")) throw new Error(`${what}, the command was not refused as read-only: ${result.text}`);
    if (await driver.evaluate(`!!document.querySelector('.approval-card')`)) throw new Error(`${what}, the person was asked`);
  };
  const turnReadOnlyOff = async () => {
    await set("agents-read-only", false);
    await page.waitForDialog("Turn read-only off?");
    await page.waitForDialog("agent-approve: Run commands");
    await shows("agents-read-only", true);
  };

  await openMcpPage(page, "Security");
  await set("agents-notice", false);
  await written("the notice turned off", (text) => /^approval_notice = false$/m.test(text));
  await set("agents-read-only", true);
  await shows("agents-read-only", true);
  await written("read-only turned on", (text) => /^read_only = true$/m.test(text));
  await page.shot("17-agents-read-only");
  await page.accessible("what holds for every agent");
  await refusedAsReadOnly("with every agent read-only");

  // Turned off, it says first what comes back; cancelled, nothing changes.
  await turnReadOnlyOff();
  await page.shot("17-agents-read-only-off");
  await page.accessible("turning read-only off");
  await page.clickButton("Cancel");
  await refusedAsReadOnly("with turning read-only off cancelled");
  await turnReadOnlyOff();
  await page.clickButton("Turn read-only off");
  await shows("agents-read-only", false);
  await written("read-only turned off", (text) => /^read_only = false$/m.test(text));

  // Every write is asked about, though the server's own box is off, for five minutes.
  await tick("Approve each in the app on agent-approve", false);
  await set("agents-every-write", true);
  await shows("agents-every-write", true);
  await waitSeconds("300");
  await written("asking before every write, for 300 seconds", (text) => /^approve_every_write = true$/m.test(text) && /^approval_wait_seconds = 300$/m.test(text));
  await leaveMcpPage(page);
  const stopped = run();
  await asked(SHELL.refused);
  await page.waitFor("the time left, counted down from 5 minutes", `/refused in 4:[0-5][0-9]\\./.test(document.querySelector('.approval-card')?.innerText ?? '') || undefined`);
  await page.shot("17-agents-approval-every-write");
  await answer("Refuse and make every agent read-only");
  const notRun = await stopped;
  if (!notRun.isError || !notRun.text.includes("the person refused it")) throw new Error(`the third button did not refuse the command: ${notRun.text}`);
  await written("read-only by the card's third button", (text) => /^read_only = true$/m.test(text));
  await refusedAsReadOnly("after the card's third button");

  await openMcpPage(page, "Security");
  await shows("agents-read-only", true);
  await turnReadOnlyOff();
  await page.clickButton("Turn read-only off");
  await shows("agents-read-only", false);
  await set("agents-every-write", false);
  await shows("agents-every-write", false);
  await waitSeconds("120");
  await set("agents-notice", true);
  await written("everything as it was", (text) =>
    ["read_only = false", "approve_every_write = false", "approval_wait_seconds = 120", "approval_notice = true"].every((line) => text.split(/\r?\n/).includes(line)),
  );
  await leaveMcpPage(page);
  log("every agent read-only and asked about before every write, turned on and off; a card's third button refuses the call and makes every agent read-only");
}

function steps() {
  return [
    {
      name: "add a connection",
      run: async (page) => {
        // The side panel's New connection: the title bar has none (SSH-271).
        await page.clickButton("New connection…", { label: true });
        await page.waitFor("the connection dialog", `!!document.querySelector('dialog[open]')`);
        await page.fill("Name", "Smoke password");
        await page.fill("Host", config.host);
        await page.fill("Port", String(config.port));
        // The user and how to log in are in the Authentication tab (SSH-269).
        await page.clickButton("Authentication");
        await page.fill("User", config.user);
        await page.select("Authentication", "password");
        await page.shot("02-add-connection");
        await page.accessible("the connection editor");
        await page.clickButton("Add connection");
        await page.waitFor("the new connection in the tree", `document.querySelectorAll('[role=treeitem]').length === 4`);
      },
    },
    {
      name: "the connection editor's sections are tabs (SSH-269)",
      run: async (page) => {
        await editorTabs(page);
      },
    },
    {
      name: "the window's own title bar: no menu bar, its buttons, no New connection, and the search (SSH-235, SSH-271)",
      run: async (page) => {
        await titleBar(page);
      },
    },
    {
      name: "the focus rings of the pages and lists that scroll are seen whole (SSH-369)",
      run: async (page) => {
        await ringsWhereItScrolls(page);
      },
    },
    {
      name: "a menu taller than the window scrolls, and its focused item has the ring (SSH-355, SSH-358)",
      run: async (page) => {
        await tallMenu(page);
      },
    },
    {
      name: "a menu whose items change while it is open stays inside the window (SSH-376)",
      run: async (page) => {
        await menuGrows(page);
      },
    },
    {
      name: "many pinned servers scroll, and the tree under them keeps its rows (SSH-356)",
      run: async (page) => {
        await manyPinned(page);
      },
    },
    {
      name: "cancel the unknown host key",
      needs: ["add a connection"],
      run: async (page) => {
        await page.open("Smoke password");
        const prompt = await page.waitForDialog("Trust this server's key?");
        await page.accessible("the server's key prompt");
        if (!/SHA256:/.test(prompt)) throw new Error(`no fingerprint in the dialog: ${prompt}`);
        if (!prompt.includes("Smoke password")) throw new Error(`the dialog does not name the connection: ${prompt}`);
        await page.shot("03-unknown-host");
        await page.clickButton("Cancel");
        // Worded from the failure's kind and values (SSH-178): the hop counted from 1.
        await page.waitForStatus("the key of hop 1 (");
        await page.waitForStatus("was not accepted.");
        await page.closeTab("Smoke password");
      },
    },
    {
      name: "accept the host key, then cancel the password",
      needs: ["add a connection"],
      run: async (page) => {
        await page.open("Smoke password");
        await page.waitForDialog("Trust this server's key?");
        await page.clickButton("Trust and connect");
        const prompt = await page.waitForDialog("Password");
        // Its password has no keychain reference: nothing offers to remember it (SSH-155).
        if (/keychain/i.test(prompt)) throw new Error(`a password with no keychain reference offers to remember it: ${prompt}`);
        await page.shot("04-password");
        await page.clickButton("Cancel");
        await page.waitForStatus("Not connected: a question was cancelled.");
        await page.closeTab("Smoke password");
      },
    },
    {
      name: "answer the password, type a command, read its output",
      needs: ["accept the host key, then cancel the password"],
      run: async (page) => {
        await page.open("Smoke password");
        // The key is known now: the password is the only question.
        await page.waitForDialog("Password");
        await page.answerSecret(config.password, "Log in");
        // The first login of the server's account: on the Windows runner, sshd logged a new local
        // account on in 15 to 28 s after the password was accepted, as Windows made its profile.
        // ci.yml makes the profile beforehand; this wait is longer still, and ends on a failure.
        await page.waitForStatusUnlessTrouble("Connected", 90_000);
        await page.noSecretInPage(config.password);
        await page.typeInTerminal(config.command);
        await page.waitForTerminal(config.expect);
        await page.shot("05-command");
        await page.accessible("a connected session");
      },
    },
    {
      name: "a dialog closed gives the focus back to the terminal it was opened from",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        // SSH-79: closing a dialog left the focus on the page's body, so the person had to click
        // the terminal again to go on typing.
        await driver.evaluate(`(document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea').focus(), true)`);
        await driver.evaluate(
          `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
        );
        await page.waitForDialog("Show all commands");
        await driver.evaluate(`document.querySelector('dialog[open]').dispatchEvent(new Event('cancel', { cancelable: true }))`);
        await page.waitFor("the palette closed, the focus back in the terminal", `!document.querySelector('dialog[open]') && !!document.activeElement?.closest('.tab-panel:not([hidden]) .xterm')`);
      },
    },
    {
      name: "the activity bar and Settings' categories are one tab stop each, moved with the arrows",
      run: async (page) => {
        await oneTabStop(page);
      },
    },
    {
      name: "Ctrl+F6 and Ctrl+Shift+F6 move the focus from region to region, out of a terminal and back",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await regionKeys(page);
      },
    },
    {
      name: "a connected connection has a dot on its icon, said in words, and the others none",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        // SSH-196 (SpelaionDB's ADR-106): the tree reads it from the core's sessions.
        await connectedDots(page, ["Smoke password"], "while it is connected");
      },
    },
    {
      name: "the session's status says whether its key exchange is post-quantum",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        // AUTH-10: the server's OpenSSH decides which. testing/docker's OpenSSH 10 agrees a
        // post-quantum exchange; the Windows runner's own agrees a classical one. Either way the
        // padlock is beside the status, with its tone, its name and what it means in its title.
        await page.waitFor("the key exchange's indicator", "!!document.querySelector('.tab-panel:not([hidden]) .session-status .session-exchange')");
        const exchange = await driver.evaluate(`(() => {
          const indicator = document.querySelector('.tab-panel:not([hidden]) .session-status .session-exchange');
          return {
            tone: indicator.dataset.tone,
            label: indicator.getAttribute('aria-label'),
            title: indicator.title,
            icon: [...indicator.querySelector('svg').classList].find((name) => name.startsWith('lucide-')),
          };
        })()`);
        // The smoke test's server has no legacy algorithm on: the padlock is closed, green or amber.
        const label = { postQuantum: "Post-quantum key exchange", classical: "Key exchange not post-quantum" }[exchange.tone];
        const icon = { postQuantum: "lucide-lock", classical: "lucide-lock-alert" }[exchange.tone];
        const meaning = { postQuantum: "Every key exchange is post-quantum: ", classical: "A key exchange is not post-quantum: " }[exchange.tone];
        // Pointed at (SSH-221): what the colour means, then the hop's three parts. This session
        // logs in with a password, which has no key of the person's.
        const [said, hop, ...more] = exchange.title.split("\n");
        if (
          label === undefined || exchange.label !== label || exchange.icon !== icon || !said.startsWith(meaning) ||
          !hop?.startsWith("Key exchange: ") || !hop.includes(". Host key: ") ||
          !hop.endsWith(". Your login: a password, with no key of yours.") || more.length > 0
        ) {
          throw new Error(`the key exchange's indicator says something else: ${JSON.stringify(exchange)}`);
        }
        log(`key exchange: ${exchange.tone} (${hop})`);
        await page.shot("05a-key-exchange");
      },
    },
    {
      name: "files dropped on a terminal whose shell reports nothing ask where they go (SSH-150)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await dropAsksWhere(page);
        else log("SSH-150's step skipped: the server's shell is cmd, which has no snippet");
      },
    },
    {
      name: "the explorer follows the shell's directory, and opens and downloads a path selected in the terminal",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await terminalPaths(page);
        else log("SSH-58's step skipped: the server's shell is cmd, which has no snippet");
      },
    },
    {
      name: "files dropped on the terminal go up to the directory its shell reported, and nothing is typed (SSH-150)",
      // The shell reports its directory once the explorer's step has given it the snippet.
      needs: ["the explorer follows the shell's directory, and opens and downloads a path selected in the terminal"],
      run: async (page) => {
        if (config.shell === "sh") await dropWhereTheShellIs(page);
        else log("SSH-150's step skipped: the server's shell is cmd, which has no snippet");
      },
    },
    {
      name: "Add to my startup file writes the snippet over the file channel, and a new shell is followed (SSH-279)",
      // The server's host key, trusted by the password step.
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await addToStartupFile(page);
        else log("SSH-279's step skipped: the server's shell is cmd, which has no snippet");
      },
    },
    {
      name: "the terminal fills its tab, and a split shows both panes filling their halves",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await panesFill(page);
      },
    },
    {
      name: "the files panel beside a terminal resizes, and its two lists share it (SSH-266)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await filesPanelResize(page);
      },
    },
    {
      name: "a terminal's search bar is over it, as wide as it, alone, beside its files and in split panes (SSH-407)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await searchBar(page);
      },
    },
    {
      name: "a letter typed in a file list goes to the first entry that starts with it (SSH-298)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await filesTypeAhead(page);
        else log("SSH-298's step skipped: the server's shell is cmd, whose root is not a Unix one");
      },
    },
    {
      name: "two folders are compared and synchronised, and a file already there is saved beside it (FILE-11, FILE-4)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await foldersSynchronised(page);
        else log("FILE-11's step skipped: the server's shell is cmd, and the step prepares its folder with sh");
      },
    },
    {
      name: "a file and a folder are uploaded with the keyboard alone, into an empty folder (SSH-357)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await filesUploadedByKeyboard(page);
        else log("SSH-357's step skipped: the server's shell is cmd, and the step prepares its folder with sh");
      },
    },
    {
      name: "the files panel beside a terminal closes from its own header (SSH-277)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await filesPanelClose(page);
      },
    },
    {
      name: "the files panel's bar holds every control in the smallest window, and Tab never slides the pane (SSH-380)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await filesBarHoldsItsControls(page);
      },
    },
    {
      name: "what the files panel's bar cannot hold in a split pane is in its menu, and Tab never slides either pane (SSH-385)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await filesBarMenuInSplitPanes(page);
      },
    },
    {
      name: "in a split tab, the tab's menu and the commands act on the pane with the focus (SSH-389)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await menuActsOnTheFocusedPane(page);
      },
    },
    {
      name: "a clean exit closes its pane, and the tab with its last pane (SSH-263)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await cleanExitClosesPane(page);
      },
    },
    {
      name: "a local shell opens beside the remote session, and in a tab of its own (SSH-108)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await localShell(page);
      },
    },
    {
      name: "each pane's status line names its connection, with the state on the right (SSH-264)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await paneNames(page);
      },
    },
    {
      name: "a server's CPU, memory and disk show in its status line once turned on in its menu (ADR-041)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await serverFigures(page);
      },
    },
    {
      name: "the command bar sends a line to exactly the sessions ticked (SSH-44)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await commandBar(page);
      },
    },
    {
      name: "a snippet goes to the session in front from its button, and from the palette after its preview (SSH-73)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await snippets(page);
      },
    },
    {
      name: "the command runner runs a line on the server ticked and shows its result (SSH-139)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await runner(page);
      },
    },
    {
      name: "move a running top to a new window and back, with no reconnect",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await moveTopAndBack(page);
      },
    },
    {
      name: "a tab moved to another window takes what is typed, however late the core names its view (SSH-391)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await movedTabTakesKeys(page);
      },
    },
    {
      name: "a settings change shows in every window and in the session already open",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await settingsLive(page);
      },
    },
    {
      name: "a session out of view tells that its command finished, when asked to (SSH-307)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        if (config.shell === "sh") await tellWhenDone(page);
        else log("SSH-307's step skipped: the server's shell is cmd, which has no printf");
      },
    },
    {
      name: "words highlighted by the person's rules, in the session already open (SSH-306)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await highlighting(page);
      },
    },
    {
      name: "an input group across two windows types into all its members, each showing the marker",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await inputGroupAcrossWindows(page);
      },
    },
    {
      name: "a download started in one window is cancelled from another (SSH-172)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await transfersTwoWindows(page);
      },
    },
    {
      name: "close the session",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        // A live session asks before it closes (SSH-23, the default setting).
        await page.shot("05b-before-close");
        await page.closeTab("Smoke password", { asks: true });
        await page.waitFor("no tab left", `document.querySelectorAll('[role=tab]').length === 0`);
        await connectedDots(page, [], "once its session is closed");
      },
    },
    {
      name: "two environment types told apart by their text, and their settings change open sessions",
      // "Smoke key" is the same server: its key is asked before the passphrase until it is known.
      needs: ["accept the host key, then cancel the password"],
      run: async (page) => {
        await environments(page);
      },
    },
    {
      name: "cancel the passphrase",
      // "Smoke key" is the same server: its key is asked before the passphrase until it is known.
      needs: ["accept the host key, then cancel the password"],
      run: async (page) => {
        await page.open("Smoke key");
        await page.waitForDialog("Unlock private key");
        await page.clickButton("Cancel");
        await page.waitForStatus("Not connected: a question was cancelled.");
        await page.closeTab("Smoke key");
      },
    },
    {
      name: "a wrong passphrase, then the right one",
      needs: ["accept the host key, then cancel the password"],
      run: async (page) => {
        await page.open("Smoke key");
        await page.waitForDialog("Unlock private key");
        await page.answerSecret("not-the-passphrase", "Unlock key");
        await page.waitForDialog("That passphrase did not unlock the key");
        await page.shot("06-passphrase-retry");
        await page.answerSecret(config.passphrase, "Unlock key");
        // A server that does not take the key asks for the password next (Windows' runner).
        const state = await page.waitFor(
          "connected, or the password",
          `(document.querySelector('dialog[open]')?.innerText.startsWith('Password') && 'password') ||
           (document.querySelector('.tab-panel:not([hidden]) .session-status .session-state > span')?.innerText === 'Connected' && 'connected') || undefined`,
        );
        if (state === "password") {
          await page.answerSecret(config.password, "Log in");
          await page.waitForStatus("Connected");
        }
        await page.noSecretInPage(config.passphrase);
        // SSH-174: its forward with `with_session` started with the session, listed with any other.
        const STATES = `[...document.querySelectorAll('#forwards-panel .transfer-state')].map((s) => s.textContent)`;
        await driver.evaluate(`document.querySelector('[aria-controls=forwards-panel]').click()`);
        await page.waitFor("the forward that started with the session, listening", `${STATES}.some((s) => s.startsWith('Listening on 127.0.0.1:'))`);
        await page.shot("06b-forward-with-session");
        await page.closeTab("Smoke key");
        await page.waitFor("the forward stopped with the last session", `${STATES}.length === 1 && ${STATES}[0] === 'Stopped'`);
        await page.clickButton("Clear stopped and failed", { label: true });
        await driver.evaluate(`document.querySelector('[aria-controls=connections-panel]').click()`);
        await page.waitFor("the connections again", `!!document.querySelector('#connections-panel')`);
      },
    },
    {
      name: "a changed key is a blocking error",
      run: async (page) => {
        await page.open("Smoke changed");
        const refused = await page.waitFor(
          "the changed-key error",
          `document.querySelector('.tab-panel:not([hidden]) .key-refused')?.innerText`,
        );
        if (!/has changed/.test(refused) || !/known_hosts, line 1/.test(refused)) {
          throw new Error(`the changed-key error does not name its file and line: ${refused}`);
        }
        // Its one button opens the known hosts page (SSH-132); nothing accepts the key.
        const offers = await driver.evaluate(
          `document.querySelectorAll('dialog[open]').length + [...document.querySelectorAll('.tab-panel:not([hidden]) .key-refused button')].filter((b) => b.innerText.trim() !== 'Open known hosts…').length`,
        );
        if (offers !== 0) throw new Error("a changed key offered a dialog or a button");
        await page.shot("07-key-changed");
        await page.clickButton("Open known hosts…");
        const page132 = await page.waitForDialog("Each server key you trusted");
        if (!/line 1/i.test(page132)) throw new Error(`the known hosts page does not show the blocking line: ${page132}`);
        await page.shot("07b-known-hosts");
        await page.clickButton("Close settings", { label: true });
        await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
        await page.closeTab("Smoke changed");
      },
    },
    {
      name: "a folder of servers opens as a grid in one input group, and spreads into tabs and back (SSH-138)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await openSeveral(page);
      },
    },
    {
      name: "servers chosen one by one with Ctrl+click open together as a grid (SSH-230)",
      needs: ["answer the password, type a command, read its output"],
      run: async (page) => {
        await chooseSeveral(page);
      },
    },
    {
      name: "open a team folder",
      run: async (page) => {
        await page.clickButton("Open team folder…", { label: true });
        await page.waitForDialog("Open team folder");
        await page.fill("Folder", dirs.team);
        await page.clickButton("Open folder");
        await page.waitFor("the team folder's group, not trusted", groupSays("Not trusted"));
        await page.shot("08-team-untrusted");
      },
    },
    {
      name: "an untrusted folder's connection does not open",
      needs: ["open a team folder"],
      run: async (page) => {
        await page.open("Team web");
        await page.waitForStatus("is not trusted yet");
        await page.closeTab("Team web");
        // Nor do its forwards start: what failed is in the colors of an error, and an alert (SSH-408).
        await startForwards(page, "Team web");
        await drawnAs(page, "the notice that the forwards did not start", treeNotice("is not trusted yet"), "failure");
      },
    },
    {
      name: "trust the team folder",
      needs: ["open a team folder"],
      run: async (page) => {
        await page.clickButton("Trust");
        await page.waitFor("the team folder trusted", `!(${groupSays("Not trusted")}) && ${groupSays("")}`);
      },
    },
    {
      name: "a pull changes the host, and turns the legacy algorithms on, while the app is open",
      needs: ["trust the team folder"],
      run: async (page) => {
        writeFileSync(dirs.teamFile, teamServer(config.host, true));
        await page.waitFor("the folder saying it has a change to review", groupSays("Changes to review: 1"));
        await page.shot("09-team-changed");
        await page.open("Team web");
        await page.waitForStatus("changed in its team folder");
        await page.closeTab("Team web");
      },
    },
    {
      name: "review and accept the change",
      needs: ["a pull changes the host, and turns the legacy algorithms on, while the app is open"],
      run: async (page) => {
        await page.clickButton("Review changes…");
        // The dialog reads the review after it opens: wait for its items.
        const review = await page.waitForDialog(TEAM_HOST_BEFORE);
        if (!review.startsWith("Changes in smoke-team") || !review.includes(config.host)) {
          throw new Error(`the review does not show the host before and after: ${review}`);
        }
        // SSH-158, ADR-019: the switch turned on is marked, as the configuration says.
        if (!review.includes("legacy_algorithms") || !review.includes("Weakens the connection")) {
          throw new Error(`the review does not mark the legacy algorithms turned on: ${review}`);
        }
        await page.shot("10-team-review");
        await page.clickButton("Accept all (1)");
        await page.waitForDialog("Nothing changed since you trusted this folder.");
        await page.clickButton("Close");
        await page.waitFor("nothing left to review", `!document.querySelector('dialog[open]') && !(${groupSays("Changes to review")})`);
      },
    },
    {
      name: "the reviewed connection opens",
      needs: ["review and accept the change", "accept the host key, then cancel the password"],
      run: async (page) => {
        await page.open("Team web");
        await page.waitForDialog("Password");
        await page.answerSecret(config.password, "Log in");
        await page.waitForStatus("Connected");
        await page.noSecretInPage(config.password);
        await page.shot("11-team-connected");
        await page.closeTab("Team web", { asks: true });
      },
    },
    {
      name: "a pinned server opens from the palette with the keyboard alone, its team folder's change reviewed first (SSH-137)",
      needs: ["the reviewed connection opens"],
      run: async (page) => {
        const row = await page.mark(
          'the tree row "Team web"',
          `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith('Team web'))`,
        );
        await driver.evaluate(
          `(() => { const e = document.querySelector(${JSON.stringify(row)}); const b = e.getBoundingClientRect();
                    e.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 10, clientY: b.top + 5 })); })()`,
        );
        await page.clickButton("Pin");
        // Pinned, it is at the top of the side panel, and no longer among the recent ones.
        await page.waitFor(
          "Team web among the pinned servers",
          `(() => { const list = document.querySelector('.at-hand'); if (!list) return false;
                    const groups = [...list.querySelectorAll('[role=group]')].map((g) => g.innerText);
                    return groups.some((g) => g.startsWith('PINNED') && g.includes('Team web')) &&
                           !groups.some((g) => g.startsWith('RECENT') && g.includes('Team web')); })()`,
        );
        await page.shot("11b-pinned");
        // A pull changes the server again: opening it from the palette shows the review first.
        writeFileSync(dirs.teamFile, teamServer(config.host));
        await page.waitFor("the folder saying it has a change to review", groupSays("Changes to review: 1"));
        // Opened without it, the palette would keep its first command selected.
        await page.waitFor("Team web still pinned", `document.querySelector('.at-hand [role=group]')?.innerText.includes('Team web')`);
        await driver.evaluate(
          `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
        );
        await page.waitForDialog("Show all commands");
        // The file is written in place: read while it was empty, the server is left out until the
        // files are looked at again, two seconds later (SSH-374). Gone while selected, it is selected
        // again once it is back (SSH-377).
        await page.waitFor(
          "the pinned server first in the palette, selected",
          `document.querySelector('dialog[open] .palette-item')?.matches('.palette-item-selected') &&
           document.querySelector('dialog[open] .palette-item-selected').innerText.startsWith('Open Team web')`,
        );
        await page.shot("11c-palette-pinned");
        await driver.pressEnter("dialog[open] .palette-search");
        // The dialog reads the review after it opens: wait for its item.
        const reviewed = await page.waitForDialog("legacy_algorithms");
        if (!reviewed.startsWith("Changes in smoke-team")) throw new Error(`the review is not the team folder's: ${reviewed}`);
        await page.clickButton("Accept all (1)");
        await page.waitForDialog("Nothing changed since you trusted this folder.");
        await page.clickButton("Close");
        // Accepted, it opens: the same as from the tree.
        await page.waitForDialog("Password");
        await page.answerSecret(config.password, "Log in");
        await page.waitForStatus("Connected");
        await page.closeTab("Team web", { asks: true });
        // The title bar's Servers menu has it first too (SSH-235), and opens it the same way, at once:
        // the change was just accepted, and it is not asked about again (SSH-242).
        await page.clickButton("Servers");
        const atTop = await page.waitFor("the Servers menu", `document.querySelector('.title-bar .menu [role=menuitem]')?.textContent.trim()`);
        if (atTop !== "Team web") throw new Error(`the Servers menu does not start with the pinned server: ${atTop}`);
        await page.shot("11d-servers-menu");
        await driver.evaluate(`document.querySelector('.title-bar .menu [role=menuitem]').click()`);
        await page.waitForDialog("Password");
        await page.answerSecret(config.password, "Log in");
        await page.waitForStatus("Connected");
        log("the title bar's Servers menu opened the pinned server");
        await page.closeTab("Team web", { asks: true });
      },
    },
    {
      name: "a pinned server whose file another program holds comes back once the file can be read (SSH-374)",
      run: async (page) => {
        await heldFileComesBack(page);
      },
    },
    {
      name: "a team folder's cluster opens in the Kubernetes view, its pulled change reviewed first (SSH-199)",
      needs: ["trust the team folder"],
      run: async (page) => {
        await teamClusterEntry(page);
      },
    },
    {
      name: "a team folder's snippet is offered once its review is accepted, and goes to a team server's session (ADR-031)",
      needs: ["the reviewed connection opens"],
      run: async (page) => {
        await teamSnippet(page);
      },
    },
    {
      name: "a newcomer is asked every missing value once",
      needs: ["trust the team folder", "accept the host key, then cancel the password"],
      run: async (page) => {
        await page.open("Team named");
        await page.waitForDialog("Values for Team named");
        await page.fill("smoke_user", config.user);
        const keychain = await driver.evaluate(`!!document.querySelector('dialog[open] input[type=password]')`);
        newcomer.keychain = keychain;
        log(keychain ? "the named secret is asked with the variable" : "no keychain here: only the variable is asked");
        if (keychain) {
          const field = await page.mark("the named secret's field", `document.querySelector('dialog[open] input[type=password]')`);
          await driver.typeInto(field, config.password);
        }
        await page.shot("12-values");
        await page.clickButton("Save and connect");
        await page.waitFor(
          "the values saved",
          `!document.querySelector('dialog[open]')?.innerText.startsWith('Values for') ||
           document.querySelector('dialog[open] .dialog-error')?.innerText`,
        ).then((done) => {
          if (typeof done === "string") throw new Error(`the values were not saved: ${done}`);
        });
        // With a keychain it connects with the secret saved; with none, a `keychain:` reference cannot
        // be read, and the session says so (SSH-83): the values were still asked only once.
        const expected = keychain ? "connected" : "no-keychain";
        const reached = await reachedOne(page);
        if (reached !== expected) throw new Error(`the first connection reached "${reached}", not "${expected}"`);
        await page.noSecretInPage(config.password);
        await page.closeTab("Team named", { asks: keychain });
      },
    },
    {
      name: "a second connection with the same values asks nothing",
      needs: ["a newcomer is asked every missing value once"],
      run: async (page) => {
        await page.open("Team second");
        const expected = newcomer.keychain ? "connected" : "no-keychain";
        const reached = await reachedOne(page);
        if (reached !== expected) throw new Error(`the second connection reached "${reached}", not "${expected}"`);
        await page.closeTab("Team second", { asks: newcomer.keychain });
      },
    },
    {
      name: "the named secret is removed in the settings",
      needs: ["a newcomer is asked every missing value once"],
      run: async (page) => {
        // Only where the system has a keychain: the newcomer's step said whether it has one.
        if (!newcomer.keychain) {
          log("SKIPPED: no keychain here, so no named secret was kept to remove");
          return;
        }
        await page.clickButton("Settings", { label: true });
        await page.clickButton("Variables and secrets");
        await page.waitForDialog("Kept");
        await page.shot("13-values-settings");
        const remove = await page.mark(
          "the named secret's Remove",
          `[...document.querySelectorAll('dialog[open] .field')].find((f) => f.querySelector('label')?.textContent.startsWith('smoke') && f.textContent.includes('Kept'))?.querySelectorAll('button')[1]`,
        );
        await driver.evaluate(`document.querySelector(${JSON.stringify(remove)}).click()`);
        await page.waitForDialog("Not given");
        await page.clickButton("Close settings", { label: true });
      },
    },
    {
      name: "the command palette lists every command and runs one (SSH-47)",
      run: async (page) => {
        // Ctrl+Shift+P, as the window hears it; its own field gets the focus.
        await driver.evaluate(
          `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'P', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))`,
        );
        await page.waitForDialog("Show all commands");
        await page.shot("16-command-palette");
        // "Open the settings" from the palette, then Settings is closed again.
        const settingsItem = await page.mark(
          "the palette's Open the settings",
          `[...document.querySelectorAll('dialog[open] .palette-item')].find((item) => item.textContent.startsWith('Open the settings'))`,
        );
        await driver.evaluate(`document.querySelector(${JSON.stringify(settingsItem)}).click()`);
        await page.waitForDialog("Shortcuts");
        await page.clickButton("Close settings", { label: true });
        await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
      },
    },
    {
      name: "the command palette keeps the selected command in sight (SSH-354)",
      run: async (page) => {
        await paletteScrolls(page);
      },
    },
    {
      name: "the command palette keeps its selected entry when its list changes while it is open (SSH-377)",
      run: async (page) => {
        await paletteListChanges(page);
      },
    },
    {
      name: "the keys page generates an ECDSA P-384 key with a passphrase, and loads it back (SSH-164, SSH-265)",
      run: async (page) => {
        await page.clickButton("Settings", { label: true });
        await page.clickButton("Keys and agents");
        await page.clickButton("Generate a key…");
        // The generate dialog opens over Settings: the last open dialog, where its buttons are.
        const top = `[...document.querySelectorAll('dialog[open]')].at(-1)`;
        const inTop = async (what, finder) => {
          const selector = await page.mark(what, `${top}?.querySelector(${JSON.stringify(finder)})`);
          await driver.evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
        };
        const topButton = async (text) => {
          const selector = await page.mark(
            `the button "${text}" of the dialog in front`,
            `[...${top}.querySelectorAll('button')].find((b) => !b.disabled && b.textContent.trim() === ${JSON.stringify(text)})`,
          );
          await driver.evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
        };
        await page.waitFor("the generate dialog", `${top}?.innerText.includes('Where to write it')`);
        // Ed25519 is chosen first, and the file is proposed under its name.
        await page.waitFor("Ed25519 chosen", `${top}.querySelector('input[type=radio][value=ed25519]')?.checked`);
        await page.waitFor("the proposed file", `[...${top}.querySelectorAll('input')].some((i) => i.value.includes('id_ed25519'))`);
        await page.shot("14-generate-key");
        await inTop("the type ECDSA", "input[type=radio][value=ecdsa]");
        await page.waitFor("the file proposed for ECDSA", `[...${top}.querySelectorAll('input')].some((i) => i.value.includes('id_ecdsa'))`);
        const p384 = await page.mark("the curve P-384", `[...${top}.querySelectorAll('[role=radio]')].find((b) => b.textContent.trim() === 'P-384')`);
        await driver.evaluate(`document.querySelector(${JSON.stringify(p384)}).click()`);
        await page.waitFor("P-384 chosen", `[...${top}.querySelectorAll('[role=radio]')].find((b) => b.textContent.trim() === 'P-384')?.getAttribute('aria-checked') === 'true'`);
        const KEY = join(dirs.top, "id_smoke_ecdsa");
        const PASSPHRASE = "smoke-key-passphrase-5d3a";
        await page.fill("Where to write it", KEY);
        // Two different passphrases are refused, and nothing is written.
        await page.fill("Passphrase", PASSPHRASE);
        await page.fill("Passphrase, again", `${PASSPHRASE}x`);
        await topButton("Generate");
        await page.waitFor("the passphrases refused", `${top}.innerText.includes('The two passphrases are not the same.')`);
        if (existsSync(KEY)) throw new Error("a key was written with two different passphrases");
        await page.fill("Passphrase", PASSPHRASE);
        await page.fill("Passphrase, again", PASSPHRASE);
        await topButton("Generate");
        const made = await page.waitFor("the key made", `(() => { const t = ${top}?.innerText ?? ''; return t.includes('ECDSA P-384') && t.includes('SHA256:') && t; })()`, 60_000);
        const sha256 = made.match(/SHA256:[A-Za-z0-9+/]{43}/)?.[0];
        if (!sha256) throw new Error(`no SHA256 fingerprint in: ${made}`);
        if (!existsSync(KEY) || !existsSync(`${KEY}.pub`)) throw new Error("the key's files were not written");
        await page.noSecretInPage(PASSPHRASE);
        await page.shot("14b-key-made");
        await topButton("Done");
        await page.waitFor("the generate dialog closed", `document.querySelectorAll('dialog[open]').length === 1`);
        // Loaded back: its passphrase is asked, and it is the same key.
        await page.clickButton("Load a key…");
        await page.waitFor("the load dialog", `${top}?.innerText.includes('Key file (OpenSSH or PuTTY)')`);
        await page.fill("Key file (OpenSSH or PuTTY)", KEY);
        await topButton("Load");
        await page.waitFor("its passphrase asked", `${top}.innerText.includes('The key has a passphrase')`);
        await page.fill("Passphrase", PASSPHRASE);
        await topButton("Load");
        const loaded = await page.waitFor("the key loaded", `(() => { const t = ${top}?.innerText ?? ''; return t.includes('ECDSA P-384') && t.includes('SHA256:') && t; })()`);
        if (!loaded.includes(sha256)) throw new Error(`the key loaded back is not the one made (${sha256}): ${loaded}`);
        await page.noSecretInPage(PASSPHRASE);
        await page.shot("14c-key-loaded");
        await topButton("Done");
        await page.waitFor("the load dialog closed", `document.querySelectorAll('dialog[open]').length === 1`);
        // The keys list shows it with its type and size.
        await page.waitFor("the key in the list with its type", `[...document.querySelectorAll('.key-item')].some((item) => item.innerText.includes('id_smoke_ecdsa') && item.innerText.includes('ECDSA P-384'))`);
        await page.clickButton("Close settings", { label: true });
        await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
      },
    },
    {
      name: "the file proposed for a new key is the one of the type chosen, whichever answer comes last (SSH-382)",
      run: async (page) => {
        await keyFileOfItsType(page);
      },
    },
    {
      name: "the keys page generates a post-quantum hybrid key, never as PuTTY's, and says Pageant cannot hold it (SSH-220)",
      run: async (page) => {
        await page.clickButton("Settings", { label: true });
        await page.clickButton("Keys and agents");
        await page.clickButton("Generate a key…");
        const top = `[...document.querySelectorAll('dialog[open]')].at(-1)`;
        const topButton = async (text) => {
          const selector = await page.mark(
            `the button "${text}" of the dialog in front`,
            `[...${top}.querySelectorAll('button')].find((b) => !b.disabled && b.textContent.trim() === ${JSON.stringify(text)})`,
          );
          await driver.evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
        };
        await page.waitFor("the generate dialog", `${top}?.innerText.includes('Where to write it')`);
        await page.waitFor("Ed25519 still chosen first", `${top}.querySelector('input[type=radio][value=ed25519]')?.checked`);
        await page.waitFor("the PuTTY format offered for Ed25519", `[...${top}.querySelectorAll('input[type=checkbox]')].some((i) => i.closest('.check-field')?.innerText.includes('PuTTY (.ppk)'))`);
        const hybrid = await page.mark("the type post-quantum hybrid", `${top}?.querySelector('input[type=radio][value=mldsa44Ed25519]')`);
        await driver.evaluate(`document.querySelector(${JSON.stringify(hybrid)}).click()`);
        await page.waitFor("the hybrid key's help, naming where it works", `${top}.innerText.includes('OpenSSH 10.6 or later')`);
        await page.waitFor("the file proposed for the hybrid key", `[...${top}.querySelectorAll('input')].some((i) => i.value.includes('id_mldsa44_ed25519'))`);
        await page.waitFor("no PuTTY format offered for it", `![...${top}.querySelectorAll('input[type=checkbox]')].some((i) => i.closest('.check-field')?.innerText.includes('PuTTY (.ppk)'))`);
        await page.shot("14d-generate-hybrid-key");
        const KEY = join(dirs.top, "id_smoke_mldsa44_ed25519");
        const PASSPHRASE = "smoke-hybrid-passphrase-9c1e";
        await page.fill("Where to write it", KEY);
        await page.fill("Passphrase", PASSPHRASE);
        await page.fill("Passphrase, again", PASSPHRASE);
        await topButton("Generate");
        const made = await page.waitFor("the hybrid key made", `(() => { const t = ${top}?.innerText ?? ''; return t.includes('ML-DSA-44 + Ed25519') && t.includes('SHA256:') && t; })()`, 60_000);
        // The public line is the text area's value, not the dialog's text.
        await page.waitFor("the hybrid public line", `${top}.querySelector('textarea')?.value.startsWith('ssh-mldsa44-ed25519 ')`);
        if (!made.includes("Pageant and KeePassXC cannot hold")) throw new Error(`the key does not say Pageant cannot hold it: ${made}`);
        if (!existsSync(KEY) || !existsSync(`${KEY}.pub`)) throw new Error("the hybrid key's files were not written");
        if (existsSync(`${KEY}.ppk`)) throw new Error("a hybrid key was written as PuTTY's .ppk");
        await page.noSecretInPage(PASSPHRASE);
        await page.shot("14e-hybrid-key-made");
        await topButton("Done");
        await page.waitFor("the generate dialog closed", `document.querySelectorAll('dialog[open]').length === 1`);
        await page.waitFor(
          "the hybrid key in the list, with its type and why Pageant is not offered",
          `[...document.querySelectorAll('.key-item')].some((item) => item.innerText.includes('id_smoke_mldsa44_ed25519') && item.innerText.includes('ML-DSA-44 + Ed25519') && item.innerText.includes('Pageant and KeePassXC cannot hold') && ![...item.querySelectorAll('button')].some((b) => b.textContent.includes('Pageant')))`,
        );
        await page.clickButton("Close settings", { label: true });
        await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
      },
    },
    {
      name: "the editor a server's file opens in is chosen in Settings' Files (SSH-170)",
      run: async (page) => {
        await page.clickButton("Settings", { label: true });
        await page.clickButton("Files");
        await page.select("Editor", "program");
        const EDITOR = join(dirs.top, "my editor", "edit.exe");
        await page.fill("Program", EDITOR);
        const editorField = await page.field("Program");
        await driver.evaluate(`document.querySelector(${JSON.stringify(editorField)}).blur()`);
        const settingsFile = join(dirs.personal, "ssh", "settings.toml");
        const savedEditor = async (expected, what) => {
          const deadline = Date.now() + 10_000;
          while (Date.now() < deadline) {
            const text = readFileSync(settingsFile, "utf8");
            if (expected(text)) return;
            await new Promise((done) => setTimeout(done, 200));
          }
          throw new Error(`settings.toml does not say ${what}: ${readFileSync(settingsFile, "utf8")}`);
        };
        // The path as TOML writes it (backslashes escaped, or a literal string), under [files].
        await savedEditor((text) => /\[files\]\r?\neditor = /.test(text) && text.includes("edit.exe"), "the program");
        await page.shot("14a-editor-program");
        await page.select("Editor", "system");
        await savedEditor((text) => !text.includes("edit.exe"), "the system's editor");
        await page.clickButton("Close settings", { label: true });
        await page.waitFor("Settings closed", `!document.querySelector('dialog[open]')`);
      },
    },
    {
      name: "Import from OpenSSH previews a file before writing anything (SSH-167)",
      run: async (page) => {
        // It is one of the other ways to add a connection, in New connection's arrow (SSH-196).
        await page.clickButton("More ways to add a connection", { label: true });
        const importItem = await page.mark("the menu's Import from OpenSSH", `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === 'Import from OpenSSH…')`);
        await driver.evaluate(`document.querySelector(${JSON.stringify(importItem)}).click()`);
        await page.waitForDialog("OpenSSH configuration");
        const importFile = await page.field("OpenSSH configuration");
        await driver.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(importFile)});
          Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, ${JSON.stringify(join(root, "crates", "spelaionssh-config", "tests", "fixtures", "openssh", "config"))});
          el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
        await page.clickButton("Read");
        await page.waitForDialog("Not imported");
        await page.shot("15-import-openssh");
        await page.clickButton("Cancel");
        await page.waitFor("the import dialog closed", `!document.querySelector('dialog[open]')`);
      },
    },
    {
      name: "a personal connection moved into the team folder is one new file there",
      needs: ["trust the team folder"],
      run: async (page) => {
        const personalFile = join(dirs.personal, "servers", "keyed.toml");
        const before = readFileSync(personalFile, "utf8");
        await menuOn(page, "Smoke key");
        await page.clickButton("Move to…");
        await page.waitForDialog("Move Smoke key");
        await page.select("Folder", `${dirs.teamRoot}\u0000`);
        await page.clickButton("Move connection");
        const movedFile = join(dirs.team, ".spelaion", "servers", "keyed.toml");
        await page.waitFor("the connection in the team folder", `!document.querySelector('dialog[open]')`);
        if (!existsSync(movedFile) || existsSync(personalFile)) throw new Error("the connection was not moved into the team folder");
        if (readFileSync(movedFile, "utf8") !== before) throw new Error("the moved file is not the same file");
        // Saved by the app: nothing to review.
        await page.waitFor("the team folder with nothing to review", `!(${groupSays("Changes to review")})`, 6000);
        await page.shot("14-moved-into-team");
      },
    },
    {
      name: "a read-only team folder is not a place to save",
      needs: ["trust the team folder"],
      run: async (page) => {
        await page.clickButton("New connection…", { label: true });
        await page.waitForDialog("Save in");
        await page.clickButton("Cancel");
        await menuOn(page, "smoke-team");
        await page.clickButton("Open read-only");
        await page.waitFor("the team folder read-only", groupSays("Read-only"));
        await page.clickButton("New connection…", { label: true });
        const adding = await page.waitFor("the connection dialog", `document.querySelector('dialog[open]')?.innerText`);
        if (adding.includes("Save in")) throw new Error("a read-only team folder was offered as a place to save");
        await page.shot("15-read-only");
        await page.clickButton("Cancel");
      },
    },
    {
      name: "the personal connections are exported, and the file read back",
      run: async (page) => {
        // SSH-74: the file is sealed with a passphrase; reading it back finds every item already here.
        const exportFile = join(dirs.top, "moved.spelaion-ssh");
        const PASSPHRASE = "smoke passphrase, long enough";
        await page.clickButton("Settings", { label: true });
        await page.clickButton("Connections");
        await page.clickButton("Export connections…");
        await page.waitForDialog("Export connections");
        await page.fill("File", exportFile);
        for (const label of ["Passphrase", "Passphrase again"]) {
          const field = await page.field(label);
          await driver.typeInto(field, PASSPHRASE);
        }
        await page.clickButton("Export");
        const exported = await page.waitForDialog("Exported:");
        log(`export: ${exported.replace(/\s+/g, " ")}`);
        await page.noSecretInPage(PASSPHRASE);
        if (!existsSync(exportFile)) throw new Error("the export wrote no file");
        const sealedText = readFileSync(exportFile).toString("latin1");
        if (sealedText.includes(config.host) || sealedText.includes("Smoke")) throw new Error("the file holds a server's text in clear");
        await page.clickButton("Close");
        await page.clickButton("Import connections…");
        await page.waitForDialog("Import connections");
        await page.fill("File", exportFile);
        await driver.typeInto(await page.field("Passphrase"), PASSPHRASE);
        await page.clickButton("Read file");
        await page.waitForDialog("One of that name is here");
        // Each server says where it would connect, before anything is imported.
        await page.waitForDialog(`Connects to ${config.host}`);
        await page.shot("16-import-preview");
        await page.clickButton("Import");
        await page.waitForDialog("Kept as it was");
        await page.noSecretInPage(PASSPHRASE);
        await page.clickButton("Close");
        await page.clickButton("Close settings", { label: true });
      },
    },
    {
      name: "the MCP server is installed in an AI client once its change is seen, and the app answers as that server (SSH-300)",
      run: async (page) => {
        await installInClients(page);
      },
    },
    {
      name: "agent access is turned on in the MCP agents page, and the audit is shown",
      run: async (page) => {
        // The page's Configuration first: the clients, the chosen one's configuration to copy.
        await openMcpPage(page, "Configuration");
        await page.waitFor(
          "Claude Code's configuration and its command line, which run the app with mcp",
          `(() => { const [json, line] = [...document.querySelectorAll('#agents-panel .mcp-code pre')].map((e) => e.textContent); return JSON.parse(json ?? '{}').mcpServers?.spelaionssh?.args?.[0] === 'mcp' && line?.startsWith('claude mcp add --scope user spelaionssh -- ') && line.endsWith(' mcp') && line; })()`,
        );
        const codex = await page.mark("the client Codex", `[...document.querySelectorAll('#agents-panel .mcp-client-name')].find((b) => b.textContent.trim() === 'Codex')`);
        await driver.evaluate(`document.querySelector(${JSON.stringify(codex)}).click()`);
        await page.waitFor(
          "Codex's table",
          `document.querySelector(${JSON.stringify(codex)})?.getAttribute('aria-pressed') === 'true' && document.querySelector('#agents-panel .mcp-code pre')?.textContent.startsWith('[mcp_servers.spelaionssh]') || undefined`,
        );
        await page.shot("17-agents-configuration");
        await page.accessible("the MCP agents page's Configuration");

        await openMcpPage(page, "Security");
        await page.waitFor("the boundary on the page", `document.querySelector('#agents-panel')?.innerText.includes('own permissions are the boundary') || undefined`);
        const runOn = await page.mark(
          "the box Run commands on changed",
          `[...document.querySelectorAll('#agents-panel input[type=checkbox]')].find((e) => e.getAttribute('aria-label') === 'Run commands on changed')`,
        );
        await driver.evaluate(`document.querySelector(${JSON.stringify(runOn)}).click()`);
        await page.waitFor("the box ticked", `document.querySelector(${JSON.stringify(runOn)})?.checked || undefined`);
        const agentsFile = join(dirs.personal, "ssh", "agents.toml");
        const written = () => existsSync(agentsFile) && /server = "changed"[\s\S]*run_commands = true/.test(readFileSync(agentsFile, "utf8"));
        for (let waited = 0; !written() && waited < 5000; waited += 100) await new Promise((done) => setTimeout(done, 100));
        if (!written()) throw new Error("turning agents on did not write the person's ssh/agents.toml");
        // SSH-232: the server's containers and a cluster's pods, each turned on apart from the server.
        for (const label of ["Read files on the containers of changed", "Run commands on the pods of cluster shop"]) {
          const box = await page.mark(
            `the box ${label}`,
            `[...document.querySelectorAll('#agents-panel input[type=checkbox]')].find((e) => e.getAttribute('aria-label') === ${JSON.stringify(label)})`,
          );
          await driver.evaluate(`document.querySelector(${JSON.stringify(box)}).click()`);
          await page.waitFor(`${label} ticked`, `document.querySelector(${JSON.stringify(box)})?.checked || undefined`);
        }
        const apart = () => {
          const text = existsSync(agentsFile) ? readFileSync(agentsFile, "utf8") : "";
          return (
            /server = "changed"\s+containers = true\s+read_files = true/.test(text) &&
            /cluster = "shop"\s+run_commands = true/.test(text)
          );
        };
        for (let waited = 0; !apart() && waited < 5000; waited += 100) await new Promise((done) => setTimeout(done, 100));
        if (!apart()) throw new Error(`the containers' and the cluster's access were not written apart: ${readFileSync(agentsFile, "utf8")}`);
        // Settings has no MCP agents of its own any more: the page holds it all.
        await page.shot("17-agents");
        await page.accessible("the MCP agents page's Security");
        await agentsActivity(page);
      },
    },
    {
      name: "on a guarded server, turning agents on and turning the person's approval off are asked twice, each as what it is; and two boxes clicked at once are both kept (SSH-353, SSH-368)",
      run: async (page) => {
        await guardedQuestions(page);
      },
    },
    {
      name: "an agent's proposal of connections is reviewed, and only the ticked are added",
      run: async (page) => {
        await agentProposals(page);
      },
    },
    {
      name: "an agent's command waits for the person's approval in the app: one approved, one refused; with a dialog open too; and every agent read-only or asked about (SSH-217, SSH-318, SSH-351)",
      needs: ["accept the host key, then cancel the password"],
      run: async (page) => {
        await approveInApp(page);
      },
    },
    {
      name: "what an agent runs is among what an update would cut, on Windows alone (SSH-428)",
      run: agentsWorkIsAskedAbout,
    },
    {
      name: "a server opens in a tool of the person's, with Enter, and the palette offers it (SSH-128)",
      run: async (page) => {
        await externalTool(page);
      },
    },
    {
      name: "a new host is confirmed and pinned by its post-quantum hybrid key, which the padlock names (SSH-221, SSH-283)",
      run: async (page) => {
        await hybridHostKey(page);
      },
    },
    {
      name: "a known host's session offers the post-quantum key its server proved, and the person adds it (SSH-219)",
      run: async (page) => {
        await gainedHostKey(page);
      },
    },
    {
      name: "a container's shell from the panel, in a pane beside its host's",
      run: async (page) => {
        await containersPanel(page);
      },
    },
    {
      name: "this machine's containers in the side panel, and one's shell in a tab",
      run: async (page) => {
        await localContainers(page);
      },
    },
    {
      name: "a workload's three pods in three panes of one input group, one line reaching all three",
      run: async (page) => {
        await workloadPanes(page);
      },
    },
    {
      name: "the person's own clusters in the side panel: a filtered pod's shell, then its workload in one group",
      run: async (page) => {
        await localKubernetes(page);
      },
    },
    {
      name: "PuTTY's sessions and WinSSHTerm's connections are imported, with no stored password (SSH-70)",
      run: async (page) => {
        // The fixtures are made up: no test reads this computer's registry or a real WinSSHTerm file.
        const fixtures = join(root, "crates", "spelaionssh-config", "tests", "fixtures");
        // Importing a server removes a password left at its path in the system's keychain (ADR-040),
        // which is the real one: each is imported under a name of the smoke's, never one the person
        // running it may have.
        const renamed = (folder, name, change) => {
          const file = join(dirs.personal, `smoke-${name}`);
          writeFileSync(file, change(readFileSync(join(fixtures, folder, name), "utf8")));
          return file;
        };
        const reg = renamed("putty", "sessions.reg", (text) => text.replace(/\\Sessions\\(?!Default%20Settings)/g, "\\Sessions\\smoke-").replaceAll('"ProxyHost"="bastion"', '"ProxyHost"="smoke-bastion"'));
        const xml = renamed("winsshterm", "connections.xml", (text) => text.replace(/<Node Name=(['"])/g, "<Node Name=$1smoke-"));
        const imports = [
          { menu: "Import from PuTTY…", field: "PuTTY's saved sessions", file: reg, count: 6, folder: "putty", said: "the proxy's stored password is not imported", secret: "made-up-proxy-password" },
          { menu: "Import from WinSSHTerm…", field: "WinSSHTerm's connections file", file: xml, count: 8, folder: "winsshterm", said: "its stored password is not imported", secret: "bWFkZS11cC1lbmNyeXB0ZWQ=" },
        ];
        for (const [index, source] of imports.entries()) {
          await page.clickButton("More ways to add a connection", { label: true });
          const item = await page.mark(`the menu's ${source.menu}`, `[...document.querySelectorAll('[role=menuitem]')].find((e) => e.textContent.trim() === ${JSON.stringify(source.menu)})`);
          await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).click()`);
          await page.waitForDialog(source.field);
          const field = await page.field(source.field);
          await driver.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(field)});
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, ${JSON.stringify(source.file)});
            el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
          await page.clickButton("Read");
          // Before anything is written: the servers it gives and the report of what it does not import.
          await page.waitForDialog("Not imported");
          await page.waitForDialog(source.said);
          await page.noSecretInPage(source.secret);
          await page.shot(`54-import-${source.folder}`);
          await page.clickButton(`Import ${source.count} servers`);
          await page.waitForDialog(`Files written under ${source.folder}/`);
          await page.noSecretInPage(source.secret);
          await page.clickButton("Close");
          await page.waitFor(`the ${source.folder} import closed`, `!document.querySelector('dialog[open]')`);
          if (index === 0 && !existsSync(join(dirs.personal, "servers", "putty", "smoke-web-1.toml"))) throw new Error("PuTTY's session web 1 was not written");
        }
        const written = join(dirs.personal, "servers", "winsshterm", "smoke-Production", "smoke-EU", "smoke-web-eu-1.toml");
        if (!existsSync(written)) throw new Error("WinSSHTerm's web-eu-1 was not written in its folders");
        for (const file of [written, join(dirs.personal, "tunnels", "putty", "via-http-proxy.example.test.toml")]) {
          const text = readFileSync(file, "utf8");
          if (imports.some((source) => text.includes(source.secret))) throw new Error(`${file} holds a stored password`);
        }
        // The tree shows their folders once the files are read.
        await page.waitFor("the imports' folders in the tree", `["putty", "winsshterm"].every((name) => [...document.querySelectorAll('[role=tree] .tree-folder .connection-name')].some((e) => e.textContent === name))`, 6000);
      },
    },
    {
      name: "a network profile of a SOCKS4 proxy has a user id and no password (SSH-316)",
      run: async (page) => {
        await socks4Profile(page);
      },
    },
    {
      name: "a network profile's program runs before its route, and stops it when it ends badly (SSH-405)",
      run: async (page) => {
        await profileProgram(page);
      },
    },
    {
      name: "a folder is made, given defaults, renamed, copied, moved and deleted from the tree (SSH-304)",
      run: async (page) => {
        await treeFolders(page);
      },
    },
    {
      name: "what was just moved, renamed or saved stays selected in the tree, in whatever order it is read (SSH-372)",
      run: async (page) => {
        await keepsSelected(page);
      },
    },
    {
      name: "a server added where access was left starts without it, and what is left elsewhere is removed from Security (SSH-319)",
      run: async (page) => {
        await leftAtPaths(page);
      },
    },
    {
      name: "a server's forwards starting, or none to start, is said as information and not as an error (SSH-408)",
      run: async (page) => {
        await forwardsNotices(page);
      },
    },
    {
      name: "the app is still running",
      run: async (page) => {
        if (!driver.alive()) throw new Error("the app ended on its own");
      },
    },
    {
      name: "the workspace comes back after a restart, and nothing connects after a crash",
      needs: ["close the session"],
      // The app runs again at the end: the steps after this one use its page.
      run: async (current) => {
        page = await restoreAfterRestart(current);
      },
    },
    {
      name: "a window whose page has died closes when the system asks it to, and one that is alive asks first (SSH-414)",
      // The app runs again at the end, as in the step before.
      run: async (current) => {
        page = await deadPagesWindows(current);
      },
    },
  ];
}
