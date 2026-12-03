// The release workflow's checks (SSH-75, `.github/workflows/release.yml`):
//
//   node scripts/release.mjs version [vX.Y.Z]   the tag, the app, its page and the crates agree;
//                                               prints `version=…` and `prerelease=…`
//   node scripts/release.mjs notes [vX.Y.Z]     the notes a new release gets, in Markdown
//   node scripts/release.mjs sizes FILE…        each installer against PERF-2, as a Markdown table
//
// Without a tag (a rehearsal) the versions must still agree, and the notes run up to HEAD.
import { execFileSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const root = resolve(import.meta.dirname, "../../..");

/** PERF-2: an installer under 20 MB (decimal megabytes, the stricter reading). */
export const INSTALLER_BUDGET = 20_000_000;

const VERSION = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

/**
 * The version every part says, checked against the tag when there is one. A version with a
 * suffix (`0.2.0-rc.1`) is a pre-release.
 */
export function checkVersions(tag, { app, page, crates }) {
  if (!VERSION.test(app)) throw new Error(`tauri.conf.json's version "${app}" is not X.Y.Z or X.Y.Z-suffix`);
  if (page !== app || crates !== app) {
    throw new Error(`The versions differ: tauri.conf.json ${app}, package.json ${page}, Cargo.toml ${crates}. Set all three.`);
  }
  if (tag && tag !== `v${app}`) throw new Error(`The tag ${tag} does not match the app's version ${app}: tag v${app}.`);
  return { version: app, prerelease: app.includes("-") };
}

/** The version in the `[workspace.package]` table of the root Cargo.toml. */
export function cratesVersion(cargoToml) {
  const table = cargoToml.split(/^\[/m).find((part) => part.startsWith("workspace.package]"));
  const match = table?.match(/^version\s*=\s*"([^"]+)"/m);
  if (!match) throw new Error("Cargo.toml has no version in [workspace.package]");
  return match[1];
}

/**
 * A new release's notes: the tag's own message when it has one, then the subject of every
 * commit since the previous release, as the coordinator wrote v0.1.0's.
 */
export function formatNotes({ version, message, subjects }) {
  const intro = message.trim() || `SpelaionSSH ${version}.`;
  const changes = subjects.length ? subjects.map((subject) => `- ${subject}`).join("\n") : "- (no commits since the previous release)";
  return `${intro}\n\n## Changes\n\n${changes}\n`;
}

/**
 * Each installer against PERF-2. The AppImage carries WebKitGTK and GTK themselves, which the
 * other installers take from the system, so it is reported and not held to the budget.
 */
export function checkSizes(files) {
  const rows = files.map(({ name, bytes }) => {
    const exempt = name.endsWith(".AppImage");
    return { name, bytes, exempt, over: !exempt && bytes >= INSTALLER_BUDGET };
  });
  const megabytes = (bytes) => (bytes / 1_000_000).toFixed(1);
  const lines = [
    "## Installer sizes (PERF-2: under 20 MB)",
    "",
    "| Installer | Size | Budget |",
    "|---|---|---|",
    ...rows.map(({ name, bytes, exempt, over }) =>
      `| ${name} | ${megabytes(bytes)} MB | ${exempt ? "not held to it: it carries WebKitGTK" : over ? "**over**" : "met"} |`),
  ];
  return { table: lines.join("\n"), over: rows.filter((row) => row.over).map((row) => row.name) };
}

function git(...args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
}

function readVersions() {
  const desktop = join(root, "apps", "desktop");
  return {
    app: JSON.parse(readFileSync(join(desktop, "src-tauri", "tauri.conf.json"), "utf8")).version,
    page: JSON.parse(readFileSync(join(desktop, "package.json"), "utf8")).version,
    crates: cratesVersion(readFileSync(join(root, "Cargo.toml"), "utf8")),
  };
}

function notes(tag) {
  const { version } = checkVersions(tag, readVersions());
  const ref = tag || "HEAD";
  // An annotated tag's message; a lightweight tag has none (its `contents` is the commit's).
  const message = tag && git("cat-file", "-t", `refs/tags/${tag}`) === "tag"
    ? git("for-each-ref", `refs/tags/${tag}`, "--format=%(contents)")
    : "";
  let previous = "";
  try {
    previous = git("describe", "--tags", "--abbrev=0", "--match", "v*", `${ref}^`);
  } catch {
    // No release before this one: every commit is new.
  }
  const range = previous ? `${previous}..${ref}` : ref;
  const log = git("log", "--no-merges", "--format=%s", range);
  return formatNotes({ version, message, subjects: log ? log.split("\n") : [] });
}

function main([command, ...args]) {
  switch (command) {
    case "version": {
      const { version, prerelease } = checkVersions(args[0] || "", readVersions());
      console.log(`version=${version}\nprerelease=${prerelease}`);
      return;
    }
    case "notes":
      process.stdout.write(notes(args[0] || ""));
      return;
    case "sizes": {
      if (args.length === 0) throw new Error("No installer given");
      const { table, over } = checkSizes(args.map((file) => ({ name: basename(file), bytes: statSync(file).size })));
      console.log(table);
      if (over.length) throw new Error(`Over PERF-2's 20 MB: ${over.join(", ")}`);
      return;
    }
    default:
      throw new Error("usage: release.mjs version [tag] | notes [tag] | sizes FILE…");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`::error::${error.message}`);
    process.exitCode = 1;
  }
}
