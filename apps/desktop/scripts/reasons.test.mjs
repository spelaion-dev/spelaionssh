// Why something was not saved, deleted, opened, tested, trusted, exported or loaded, worded in
// each language from its typed reason (SSH-206): every kind has its text in English and Spanish,
// every value comes through as it came, and no English sentence is left in the Spanish line.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { errorDetail } from "../src/connections.ts";
import { reasonSaid, settingProblemSaid } from "../src/reasons.ts";
import { sayText } from "../src/sessionState.ts";

/** A `t` of one language, as i18next fills `{{placeholders}}`; a missing key or value fails. */
function translator(locale) {
  const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
  return (key, values = {}) => {
    const text = texts[key.replace(/^shell:/, "")];
    assert.ok(text, `${locale}: ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => {
      assert.ok(name in values, `${locale}: ${key} has no value for {{${name}}}`);
      return String(values[name]);
    });
  };
}

/** The kinds a union of the bindings names, so a new one with no example here fails. A type
 *  the bindings write as `<type>_Serialize | <type>_Deserialize` is read from its `_Serialize`
 *  half, the one the page receives. */
function kindsOf(type) {
  const bindings = readFileSync(resolve(import.meta.dirname, "../src/bindings.ts"), "utf8");
  if (bindings.includes(`export type ${type} = ${type}_Serialize | ${type}_Deserialize;`)) return kindsOf(`${type}_Serialize`);
  const start = bindings.indexOf(`export type ${type} =`);
  assert.ok(start >= 0, type);
  const end = bindings.indexOf("\nexport type", start + 1);
  const body = bindings.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, "");
  return new Set([...body.matchAll(/kind: "(\w+)"/g)].map((match) => match[1]));
}

const SYSTEM = "Access is denied. (os error 5)";
const problem = {
  file: "/p/servers/web.toml",
  line: 3,
  column: 7,
  reason: { kind: "toml", detail: "invalid type: string \"x\", expected u16" },
};

/** Each reason, and the values its line must keep as they came. */
const reasons = [
  [{ kind: "io", file: "/p/ssh/settings.toml", detail: SYSTEM }, ["/p/ssh/settings.toml", SYSTEM]],
  [{ kind: "system", detail: SYSTEM }, [SYSTEM]],
  [{ kind: "wouldNotReadBack", file: "/p/x.toml", detail: "a value differs" }, ["/p/x.toml", "a value differs"]],
  [{ kind: "fileDoesNotLoad", problem }, ["/p/servers/web.toml:3:7", problem.reason.detail]],
  [{ kind: "folderNotOpen", folder: "/teams/ops" }, ["/teams/ops"]],
  [{ kind: "notTeamFolder", path: "/repo" }, ["/repo"]],
  [{ kind: "folderUnreachable", path: "//share/ops", detail: SYSTEM }, ["//share/ops", SYSTEM]],
  [{ kind: "missingVariables", names: ["user.name", "token"] }, ["user.name", "token"]],
  [
    {
      kind: "invalidConnection",
      connection: "web",
      problem: {
        kind: "problems",
        file: "/p/servers/web.toml",
        problems: [
          { problem: { kind: "zero", field: "port" }, from: null },
          { problem: { kind: "loginCommandEmpty", number: 2 }, from: "/p/servers/_defaults.toml" },
          { problem: { kind: "route", file: "/p/ssh/networks/vpn.toml", problem: { kind: "hopNoHost", hop: 3 } }, from: null },
        ],
      },
    },
    ["web", "/p/servers/web.toml", "port", "2", "/p/servers/_defaults.toml", "/p/ssh/networks/vpn.toml", "3"],
  ],
  [
    { kind: "invalidConnection", connection: "web", problem: { kind: "folderDoesNotLoad", problem } },
    ["web", "/p/servers/web.toml:3:7", problem.reason.detail],
  ],
  [
    {
      kind: "invalidConnection",
      connection: "web",
      problem: {
        kind: "variables",
        file: "/p/servers/web.toml",
        problems: [
          { kind: "notInEnvironment", label: { kind: "server", field: "host" }, from: null, name: "WEB_HOST" },
          {
            kind: "malformed",
            label: { kind: "profile", name: "vpn", text: { kind: "hopUser", hop: 2 } },
            from: null,
            error: { kind: "notAVariable", inside: "x" },
          },
        ],
      },
    },
    ["web", "/p/servers/web.toml", "host", "WEB_HOST", "vpn", "2", "x"],
  ],
  [
    { kind: "invalidConnection", connection: "shells/pwsh", problem: { kind: "programNotOnPath", program: "pwsh" } },
    ["shells/pwsh", "pwsh"],
  ],
  // A cluster entry (SSH-250): every kind of problem, its values as the file wrote them.
  [
    {
      kind: "invalidCluster",
      cluster: "panes",
      problem: {
        kind: "problems",
        file: "/p/clusters/panes.toml",
        problems: [
          { kind: "context", context: "-x" },
          { kind: "namespace", namespace: "--all-namespaces" },
          { kind: "selectorAndWorkload" },
          { kind: "selectorEmpty" },
          { kind: "selectorKey", label: "a=b,c" },
          { kind: "selectorValue", label: "tier", value: "$(id)" },
          { kind: "workloadName", name: "web;id" },
          { kind: "serverId", id: "../servers/kubehost", reason: "dotName" },
          { kind: "noSuchServer", id: "elsewhere", team: true },
          { kind: "noSuchServer", id: "nowhere", team: false },
          { kind: "envUnknown", label: "staging-ish", id: "staging-ish", known: ["prod", "test"] },
          { kind: "envTypesDoNotLoad", label: "prod", problem },
        ],
      },
    },
    [
      "panes",
      "/p/clusters/panes.toml",
      "-x",
      "--all-namespaces",
      "a=b,c",
      "tier",
      "$(id)",
      "web;id",
      "../servers/kubehost",
      "elsewhere",
      "nowhere",
      "staging-ish",
      "prod, test",
      "prod",
      "/p/servers/web.toml:3:7",
      problem.reason.detail,
    ],
  ],
  [
    {
      kind: "invalidCluster",
      cluster: "panes",
      problem: {
        kind: "variables",
        file: "/p/clusters/panes.toml",
        problems: [{ kind: "notInEnvironment", label: { kind: "cluster", key: "context" }, from: null, name: "KUBE_CONTEXT" }],
      },
    },
    ["panes", "/p/clusters/panes.toml", "context", "KUBE_CONTEXT"],
  ],
  [
    { kind: "invalidCluster", cluster: "panes", problem: { kind: "doesNotLoad", problem } },
    ["panes", "/p/servers/web.toml:3:7", problem.reason.detail],
  ],
  [{ kind: "localShellNotServer", connection: "shells/pwsh" }, ["shells/pwsh"]],
  [{ kind: "notSsh" }, []],
  [{ kind: "programNotFile", program: "/opt/x/vncviewer" }, ["/opt/x/vncviewer"]],
  [{ kind: "programNotOnPath", program: "pwsh" }, ["pwsh"]],
  [{ kind: "programDidNotStart", program: "code", detail: SYSTEM }, ["code", SYSTEM]],
  [{ kind: "noTextEditor", editors: ["gnome-text-editor", "kate"] }, ["gnome-text-editor", "kate"]],
  [
    {
      kind: "secretsNotRead",
      problem: {
        kind: "program",
        whose: { kind: "hop", number: 2, host: "bastion" },
        program: "onePassword",
        how: { kind: "exited", program: "op", status: "exit code: 1" },
        output: "not signed in",
      },
    },
    ["2", "bastion", "op", "exit code: 1", "not signed in"],
  ],
  [
    {
      kind: "secretsNotRead",
      problem: { kind: "keychain", whose: { kind: "proxy", host: "proxy.corp" }, problem: { kind: "failed", entry: "web", detail: SYSTEM } },
    },
    ["proxy.corp", "web", SYSTEM],
  ],
  [
    { kind: "secretsNotRead", problem: { kind: "env", whose: { kind: "hop", number: 1, host: "web" }, variable: "WEB_PASSWORD" } },
    ["1", "web", "WEB_PASSWORD"],
  ],
  [{ kind: "secretsStopped" }, []],
  [{ kind: "keychainUnavailable" }, []],
  [{ kind: "keychainFailed", entry: "spelaionssh/web", detail: SYSTEM }, ["spelaionssh/web", SYSTEM]],
  [{ kind: "keychainNotKept", entry: "spelaionssh/web" }, ["spelaionssh/web"]],
  [{ kind: "hopPasswordLeft", number: 2, why: { kind: "keychainFailed", entry: "~/tunnel/bastion/2/password", detail: SYSTEM } }, ["2", "~/tunnel/bastion/2/password", SYSTEM]],
  [{ kind: "proxyPasswordLeft", why: { kind: "keychainFailed", entry: "~/tunnel/bastion/proxy/password", detail: SYSTEM } }, ["~/tunnel/bastion/proxy/password", SYSTEM]],
  [{ kind: "serverChanged" }, []],
  [{ kind: "serverPasswordLeft", why: { kind: "keychainUnavailable" } }, []],
  [{ kind: "keyPathEmpty" }, []],
  [{ kind: "keyExists", path: "/h/.ssh/id_ed25519" }, ["/h/.ssh/id_ed25519"]],
  [{ kind: "keyWrongPassphrase", path: "/h/.ssh/id_ed25519" }, ["/h/.ssh/id_ed25519"]],
  [{ kind: "notAKey", path: "/h/.ssh/x", detail: "no PEM block" }, ["/h/.ssh/x", "no PEM block"]],
  [{ kind: "keyNeedsPassphrase", path: "/h/.ssh/x" }, ["/h/.ssh/x"]],
  [{ kind: "notAPublicKey", detail: "unknown key type" }, ["unknown key type"]],
  [{ kind: "keyNotReadBack", path: "/h/.ssh/id_ed25519" }, ["/h/.ssh/id_ed25519"]],
  [{ kind: "keyNotListed", path: "/h/.ssh/id_ed25519" }, ["/h/.ssh/id_ed25519"]],
  [{ kind: "keyPassphraseNeeded", path: "/h/.ssh/id_ecdsa" }, ["/h/.ssh/id_ecdsa"]],
  [{ kind: "keyRsaSize", bits: 1024 }, ["1024"]],
  [{ kind: "keyNoPrivateFormat" }, []],
  [{ kind: "keyKdfOutOfRange", setting: "argon2Memory", value: 4, min: 8, max: 1048576 }, ["4", "8", "1048576"]],
  [{ kind: "keyKdfOutOfRange", setting: "bcryptRounds", value: 0, min: 1, max: 1024 }, ["0", "1", "1024"]],
  [{ kind: "keyNoComment", path: "/h/.ssh/id.pem" }, ["/h/.ssh/id.pem"]],
  [{ kind: "keyNotForPutty", algorithm: "ssh-mldsa44-ed25519" }, ["ssh-mldsa44-ed25519"]],
  [
    { kind: "keyUnreadable", problem: { kind: "wrongPassphrase", path: "/h/.ssh/id_rsa", asked: 3 } },
    ["/h/.ssh/id_rsa", "3"],
  ],
  [
    { kind: "keyUnreadable", problem: { kind: "unsupportedCipher", path: "/h/.ssh/old", cipher: "DES-EDE3-CBC" } },
    ["/h/.ssh/old", "DES-EDE3-CBC"],
  ],
  [{ kind: "agentNotRunning", agent: "openSsh", detail: SYSTEM }, [SYSTEM]],
  [{ kind: "agentRefused", agent: "pageant", detail: "agent refused operation" }, ["Pageant", "agent refused operation"]],
  [{ kind: "agentNotHere", agent: "sshAgent" }, ["ssh-agent"]],
  [{ kind: "agentCannotHoldHybrid", agent: "pageant", algorithm: "ssh-mldsa44-ed25519" }, ["Pageant", "ssh-mldsa44-ed25519"]],
  [{ kind: "hostLineGone", file: "/p/known_hosts", line: 7 }, ["/p/known_hosts", "7"]],
  ...["empty", "space", "notPatterns"].map((why) => [{ kind: "invalidHosts", problem: why }, []]),
  ...["notAKeyLine", "certificate", "typeMismatch", "unreadable"].map((why) => [{ kind: "invalidAuthorityKey", problem: why }, []]),
  [{ kind: "notTheAppsFile", file: "/h/.ssh/known_hosts" }, ["/h/.ssh/known_hosts"]],
  [{ kind: "hostKeyNotOffered" }, []],
  [{ kind: "stateFolder", path: "/p/state", detail: SYSTEM }, ["/p/state", SYSTEM]],
  [{ kind: "stateOpen", path: "/p/state.db", detail: "database is locked" }, ["/p/state.db", "database is locked"]],
  [{ kind: "stateNewer", path: "/p/state.db", found: 9, supported: 3 }, ["/p/state.db", "9", "3"]],
  [{ kind: "stateNotShared", path: "/p/state.db", mode: "delete" }, ["/p/state.db", "delete"]],
  [{ kind: "stateMigration", path: "/p/state.db", version: 4, detail: "no such table" }, ["/p/state.db", "4", "no such table"]],
  [{ kind: "stateDatabase", path: "/p/state.db", detail: "disk I/O error" }, ["/p/state.db", "disk I/O error"]],
  [{ kind: "stateFolderNotText", folder: "/teams/x" }, ["/teams/x"]],
  [{ kind: "stateThread", path: "/p/state.db", detail: SYSTEM }, ["/p/state.db", SYSTEM]],
  [{ kind: "stateStopped" }, []],
  ...["empty", "emptyPart", "dotName", "badCharacter", "spaceOrDot", "reserved", "underscore"].map((why) => [
    { kind: "invalidProfileName", name: "con", problem: why },
    ["con"],
  ]),
  [
    {
      kind: "invalidProfile",
      problem: {
        kind: "route",
        file: "/p/ssh/networks/vpn.toml",
        problems: [
          { kind: "programBeforeInTeamFolder", program: "tailscale" },
          { kind: "hopNoHost", hop: 2 },
          { kind: "hopPortZero", hop: 3 },
        ],
      },
    },
    ["/p/ssh/networks/vpn.toml", "tailscale", "[before]", "2", "3"],
  ],
  [
    {
      kind: "invalidProfile",
      problem: {
        kind: "route",
        file: "/p/ssh/networks/vpn.toml",
        problems: [
          { kind: "programBeforeForTeamServer", program: "tailscale" },
          { kind: "programBeforeReplaced", problem: { kind: "tooLong", text: "args", max: 4000 } },
          { kind: "programBeforeElsewhere", program: "C:/vpn/up.exe" },
        ],
      },
    },
    ["/p/ssh/networks/vpn.toml", "tailscale", "[before]", "before.args", "4000", "before.program", "C:/vpn/up.exe"],
  ],
  [{ kind: "profileNotValid", problem: { kind: "keepaliveCount", max: 100 } }, ["100"]],
  [{ kind: "profileNotValid", problem: { kind: "empty", value: "ssmTarget" } }, ["ssm.target"]],
  [{ kind: "profileNotValid", problem: { kind: "before", problem: { kind: "noProgram" } } }, ["before.program"]],
  [{ kind: "profileNotValid", problem: { kind: "before", problem: { kind: "timeout", max: 600 } } }, ["before.timeout", "600"]],
  [{ kind: "profileNotValid", problem: { kind: "before", problem: { kind: "tooLong", text: "args", max: 4000 } } }, ["before.args", "4000"]],
  [{ kind: "profileNotValid", problem: { kind: "before", problem: { kind: "otherVariable", text: "args" } } }, ["before.args", "${user.…}"]],
  [{ kind: "profileInUse", name: "bastion", servers: ["web", "db"] }, ["bastion", "web", "db"]],
  [{ kind: "profileExists", name: "bastion" }, ["bastion"]],
  [{ kind: "profileChanged", name: "bastion" }, ["bastion"]],
  [{ kind: "profileDoesNotLoad", name: "bastion" }, ["bastion"]],
  [{ kind: "noProfile", name: "bastion" }, ["bastion"]],
  [{ kind: "invalidSchemeId", id: "a b" }, ["a b"]],
  [{ kind: "builtInScheme", id: "dark" }, ["dark"]],
  [{ kind: "invalidScheme", problem: { kind: "notAColor", field: "background", color: "\"#12345\"" } }, ["background", "\"#12345\""]],
  [{ kind: "noScheme", id: "mine" }, ["mine"]],
  [{ kind: "schemeColors", found: 15 }, ["15"]],
  [{ kind: "invalidTools", problem: { kind: "timeLimit", name: "vnc", max: 600 } }, ["vnc", "600"]],
  [
    { kind: "invalidTools", problem: { kind: "argument", name: "vnc", problem: { kind: "notAPlaceholder", name: "pass" } } },
    ["vnc", "pass"],
  ],
  [{ kind: "invalidSnippet", problem: { kind: "lineNotAVariable", name: "HOME" } }, ["HOME"]],
  [{ kind: "invalidSnippet", problem: { kind: "invalidId", id: "a b", problem: "badCharacter" } }, ["a b"]],
  [{ kind: "noSnippet", id: "deploy" }, ["deploy"]],
  [{ kind: "noTool", server: "web", name: "vnc" }, ["web", "vnc"]],
  [{ kind: "toolNotSetUp", name: "vnc" }, ["vnc"]],
  [{ kind: "toolNoPort", name: "vnc" }, ["vnc"]],
  [{ kind: "routeNoHops" }, []],
  [{ kind: "notImportable", file: "C:/Users/ana/sessions.reg", problem: { kind: "notARegistryExport" } }, ["C:/Users/ana/sessions.reg", "REGEDIT4"]],
  [{ kind: "notImportable", file: "C:/Users/ana/sessions.reg", problem: { kind: "registryLine", line: 4, problem: { kind: "notADword", name: "PortNumber" } } }, ["C:/Users/ana/sessions.reg", "4", "PortNumber"]],
  [{ kind: "notImportable", file: "C:/Users/ana/sessions.reg", problem: { kind: "registryLine", line: 2, problem: { kind: "keyNotClosed", text: "[HKEY_CURRENT_USER" } } }, ["[HKEY_CURRENT_USER"]],
  [{ kind: "notImportable", file: "C:/Users/ana/sessions.reg", problem: { kind: "registryLine", line: 1, problem: { kind: "notUtf16" } } }, ["UTF-16"]],
  [{ kind: "notImportable", file: "C:/Users/ana/sessions.reg", problem: { kind: "registryLine", line: 7, problem: { kind: "notAValue" } } }, ["7"]],
  [{ kind: "notImportable", file: "C:/Users/ana/sessions.reg", problem: { kind: "registryLine", line: 9, problem: { kind: "stringNotEnded", name: "HostName" } } }, ["HostName"]],
  [{ kind: "notImportable", file: "/home/ana/.putty/sessions/web", problem: { kind: "unreadable", detail: "Access is denied. (os error 5)" } }, ["Access is denied. (os error 5)"]],
  [{ kind: "notImportable", file: "C:/Users/ana/connections.xml", problem: { kind: "notXml", detail: "unexpected end of stream" } }, ["unexpected end of stream"]],
  [{ kind: "notImportable", file: "C:/Users/ana/connections.xml", problem: { kind: "notWinSshTerm", root: "mrng:Connections" } }, ["<mrng:Connections>", "<WinSSHTerm>"]],
  [{ kind: "puttyNeedsExport" }, []],
  [{ kind: "importProfileNotWritten", profile: "putty/via-socks-gw" }, ["putty/via-socks-gw"]],
  [{ kind: "kubernetesForward" }, []],
  [{ kind: "unknownServer", server: "web" }, ["web"]],
  [{ kind: "unknownCluster", cluster: "shop" }, ["shop"]],
  [{ kind: "needsSecondConfirmation", server: "db", environment: null }, ["db"]],
  [{ kind: "needsSecondConfirmation", server: "db", environment: { kind: "written", text: "Staging" } }, ["db", "Staging"]],
  [{ kind: "needsSecondConfirmation", server: "db", environment: { kind: "builtIn", id: "prod" } }, ["db"]],
  [{ kind: "shellsOnAServerOnly", target: "web" }, ["web"]],
  [{ kind: "approvalOnAServerOnly", target: "web" }, ["web"]],
  [{ kind: "waitOutOfRange", seconds: 9, shortest: 10, longest: 600 }, ["9", "10", "600"]],
  [{ kind: "notAsked", what: "user.name" }, ["user.name"]],
  [{ kind: "notNamedSecret", entry: "spelaionssh/x" }, ["spelaionssh/x"]],
  [{ kind: "invalidVariableName", name: "a b" }, ["a b"]],
  [{ kind: "emptyVariable", name: "token" }, ["token"]],
  ...["empty", "tooLong", "firstCharacter", "characters"].map((why) => [
    { kind: "invalidContainerName", name: "-x", problem: why },
    ["-x"],
  ]),
  [{ kind: "engineSaid", engine: "docker", detail: "No such container: web" }, ["docker", "No such container: web"]],
  [{ kind: "noFreeSession", detail: "open failed" }, ["open failed"]],
  [
    { kind: "hostUnavailable", failure: { kind: "hop", hop: { number: 1, host: "bastion" }, problem: { kind: "said", detail: "early eof" } }, said: null },
    ["1", "bastion", "early eof"],
  ],
  [
    {
      kind: "hostUnavailable",
      failure: { kind: "beforeConnect", tool: "vpn-up", problem: { kind: "exited", code: 4 } },
      said: "no route to the vpn",
    },
    ["vpn-up", "4", "no route to the vpn"],
  ],
  [{ kind: "engineNotHere", engine: "podman" }, ["podman"]],
  [{ kind: "engineNoAnswer", engine: "docker", seconds: 20 }, ["docker", "20"]],
  [{ kind: "engineDidNotStart", engine: "docker", detail: SYSTEM }, ["docker", SYSTEM]],
  [{ kind: "kubectlMissing", why: { kind: "notOnHost" } }, []],
  [{ kind: "kubectlMissing", why: { kind: "missing", missing: { kind: "notOnPath", program: "kubectl" } } }, ["kubectl"]],
  [{ kind: "kubectlMissing", why: { kind: "didNotStart", program: "/usr/bin/kubectl", detail: SYSTEM } }, ["/usr/bin/kubectl", SYSTEM]],
  ...["context", "namespace", "pod", "container", "port", "service", "label", "labelValue", "sentToHost"].map((what) => [
    { kind: "kubeBadName", what, name: "a b" },
    ["a b"],
  ]),
  [{ kind: "kubeUnauthorized", detail: "error: You must be logged in" }, ["error: You must be logged in"]],
  [{ kind: "kubeForbidden", detail: "pods is forbidden" }, ["pods is forbidden"]],
  [{ kind: "kubeUnreachable", detail: "dial tcp: i/o timeout" }, ["dial tcp: i/o timeout"]],
  [{ kind: "kubectlTimedOut", seconds: 30 }, ["30"]],
  [{ kind: "kubectlFailed", detail: "exit status 1" }, ["exit status 1"]],
  [{ kind: "kubectlUnreadable", detail: "expected value at line 1" }, ["expected value at line 1"]],
  [{ kind: "noWorkload", workload: "deployment", name: "api", namespace: "prod" }, ["deployment", "api", "prod"]],
  [{ kind: "noPods" }, []],
  [{ kind: "portForwardOnHost" }, []],
  [{ kind: "updateInstalling" }, []],
  [{ kind: "sessionGone", session: 4 }, ["4"]],
  [{ kind: "groupGone", group: 2 }, ["2"]],
  [
    { kind: "filesUnavailable", failure: { kind: "route", problem: { kind: "closed" } }, said: null },
    [],
  ],
  ...["acceptKey", "giveSecret", "checkKey"].map((action) => [
    {
      kind: "filesNeedPerson",
      action,
      failure: { kind: "hostKeyRejected", hop: { number: 1, host: "web" } },
    },
    ["1", "web"],
  ]),
  [{ kind: "noSftp", detail: "subsystem request failed" }, ["subsystem request failed"]],
  [{ kind: "sftpStartLost", server: "web" }, ["web"]],
  [{ kind: "sftpStartClosed", server: "web" }, ["web"]],
  [{ kind: "noSuchFile", path: "/etc/x" }, ["/etc/x"]],
  [{ kind: "permissionDenied", path: "/etc/x" }, ["/etc/x"]],
  [{ kind: "fileFailed", path: "/etc/x", detail: "Failure" }, ["/etc/x", "Failure"]],
  [{ kind: "notARegularFile", path: "/dev/null" }, ["/dev/null"]],
  [{ kind: "uploadNotProtected", path: "/srv/team/plan.txt" }, ["/srv/team/plan.txt"]],
  [{ kind: "startupFileNotLogin", file: "~/.bashrc" }, ["~/.bashrc"]],
  [{ kind: "unsafeName", folder: "/srv/shared", name: "NUL.txt" }, ["/srv/shared", "NUL.txt"]],
  [{ kind: "fileTimedOut", path: "/etc/x" }, ["/etc/x"]],
  [{ kind: "mayHaveRun", path: "/etc/x" }, ["/etc/x"]],
  [{ kind: "connectionLost", path: "/etc/x", server: "web" }, ["/etc/x", "web"]],
  [{ kind: "channelClosed", path: "/etc/x", server: "web" }, ["/etc/x", "web"]],
  [{ kind: "unknownNameEncoding", encoding: "klingon" }, ["klingon"]],
  [{ kind: "notInNameEncoding", name: "año", encoding: "us-ascii" }, ["año", "us-ascii"]],
  [{ kind: "notAFolder", path: "/tmp/x" }, ["/tmp/x"]],
  [{ kind: "homeUnknown", detail: SYSTEM }, [SYSTEM]],
  [{ kind: "downloadsUnknown", detail: SYSTEM }, [SYSTEM]],
  [{ kind: "nameNotLocal", path: "/etc/a:b" }, ["/etc/a:b"]],
  [{ kind: "nameNotRemote", path: "C:/x" }, ["C:/x"]],
  [{ kind: "wrongPassphraseOrChanged" }, []],
  [{ kind: "notOurs" }, []],
  [{ kind: "tooLarge" }, []],
  [{ kind: "passphraseTooShort", min: 12 }, ["12"]],
  [{ kind: "encryptionFailed", detail: "aead error" }, ["aead error"]],
  [{ kind: "passphrasesDiffer" }, []],
  [{ kind: "invalidItemName", name: "a:b", problem: "badCharacter" }, ["a:b"]],
  [{ kind: "itemNotWritten", detail: "unsupported rust type" }, ["unsupported rust type"]],
  [{ kind: "notALink", url: "ht!tp", detail: "relative URL without a base" }, ["ht!tp", "relative URL without a base"]],
  [{ kind: "linkHasNoHost", url: "http://" }, ["http://"]],
  [{ kind: "linkScheme", scheme: "file" }, ["file"]],
  [{ kind: "quickEmpty" }, []],
  [{ kind: "quickScheme", scheme: "rdp" }, ["rdp"]],
  [{ kind: "quickNoUser", host: "web-1" }, ["web-1"]],
  [{ kind: "quickTelnetUser" }, []],
  [{ kind: "quickNoHost" }, []],
  [{ kind: "quickPort", port: "99999" }, ["99999"]],
  [{ kind: "quickHost" }, []],
  [{ kind: "homeFolderNotFound" }, []],
  [{ kind: "programWillNotLast" }, []],
  [{ kind: "clientFileNotText", file: "/h/.claude.json" }, ["/h/.claude.json"]],
  [{ kind: "clientFileMistake", file: "/h/.claude.json", line: 31, column: 7 }, ["/h/.claude.json", "31", "7"]],
  [{ kind: "clientFileNotSettings", file: "/h/.claude.json" }, ["/h/.claude.json"]],
  [{ kind: "clientServersNotATable", file: "/h/.claude.json" }, ["/h/.claude.json"]],
  [{ kind: "clientEntryNotOurs", file: "/h/.claude.json" }, ["/h/.claude.json"]],
  [{ kind: "clientFileOtherWay", file: "/h/.codex/config.toml" }, ["/h/.codex/config.toml"]],
  [{ kind: "clientFileChanged", file: "/h/.claude.json" }, ["/h/.claude.json"]],
  // An agent's proposal of connections (SSH-276, ADR-035).
  [{ kind: "noProposal" }, []],
  [{ kind: "proposalAnswered", state: "refused" }, []],
  [{ kind: "proposalDestination", destination: "/etc", rule: { kind: "absolute" } }, ["/etc"]],
  [{ kind: "proposalDestination", destination: "_x/agents", rule: { kind: "underscore" } }, ["_x/agents"]],
  [{ kind: "proposalDestination", destination: "a/b/c/d/e/f/g/h/i", rule: { kind: "tooDeep" } }, ["a/b/c/d/e/f/g/h/i"]],
  [{ kind: "proposalDestination", destination: "agents/con", rule: { kind: "notAFolder", problem: "reserved" } }, ["agents/con"]],
  [{ kind: "proposalDestination", destination: "x", rule: { kind: "other", rule: "the destination's rule" } }, ["the destination's rule"]],
];

/** Each setting's problem, and the values its line must keep. */
const settings = [
  [{ kind: "interfaceSize", found: 95 }, ["95"]],
  [{ kind: "fontName" }, []],
  [{ kind: "fontSize", found: 99 }, ["99"]],
  [{ kind: "scrollback", found: 2000000 }, ["2000000"]],
  [{ kind: "termType" }, []],
  [{ kind: "schemeName" }, []],
  [{ kind: "highlightRules", max: 50 }, ["50"]],
  [{ kind: "highlightId", id: "a b" }, ["a b"]],
  [{ kind: "highlightText", id: "warn", max: 200 }, ["warn", "200"]],
  [{ kind: "windowTitle" }, []],
  [{ kind: "unknownPlaceholder", placeholder: "{port}" }, ["{port}"]],
  [{ kind: "openAskAbove", found: 501 }, ["501"]],
  [{ kind: "keepaliveInterval", found: 9000 }, ["9000"]],
  [{ kind: "x11Display", display: "localhost" }, ["localhost"]],
  [{ kind: "lockUnusedKeys", found: 2000 }, ["2000"]],
  [{ kind: "controlCharacter" }, []],
  [{ kind: "argumentsWithoutProgram" }, []],
  [{ kind: "notFullPath", path: "logs" }, ["logs"]],
  [{ kind: "logFolderNotFullPath" }, []],
  [{ kind: "logFileNameLength", max: 200 }, ["200"]],
  [{ kind: "logFileNameSeparator" }, []],
  [{ kind: "unclosedPlaceholder" }, []],
  [{ kind: "unknownLogPlaceholder", placeholder: "{port}", known: ["{name}", "{host}"] }, ["{port}", "{name}", "{host}"]],
  [{ kind: "notCommandId", command: "Open-Tab" }, ["Open-Tab"]],
  [{ kind: "shortcut", command: "command_palette", problem: { kind: "noKey" } }, ["command_palette"]],
  [{ kind: "shortcut", command: "command_palette", problem: { kind: "modifiers", keys: "Ctrl+Ctrl+P" } }, ["Ctrl+Ctrl+P"]],
  [{ kind: "shortcut", command: "command_palette", problem: { kind: "notAKey", key: "Banana" } }, ["Banana"]],
  [{ kind: "shortcut", command: "command_palette", problem: { kind: "needsCtrlOrAlt", keys: "P" } }, ["command_palette", "P"]],
];

/** Words both languages may share: names of things, never English of ours. */
const SHARED = new Set([
  "spelaionssh", "known_hosts", "ssh", "sftp", "telnet", "kubectl", "path", "pageant", "openssh", "sqlite", "wal",
  "schema_version", "keyring", "kwallet", "keepassxc", "gnome", "secret", "service", "linux", "windows", "host",
  "hosts", "http", "https", "tools", "toml", "utf", "files", "name_encoding", "logs", "home", "users", "spelaion",
  "agent", "shell", "xterm", "color", "ctrl", "shift", "alt", "pagedown", "pods", "user", "port", "name", "bits", "argon", "argon2", "kib", "bcrypt", "rsa",
  "spelaionssh's", "mcp", "kubernetes", "example", "pwsh", "bastion", "proxy", "background", "kubectl's",
  // Keys of the files, written as the files write them.
  "session", "login_commands", "hops", "keepalive_count", "time_limit", "1password", "keygen", "256color", "rrggbb", "tags", "scheme", "server",
  // A cluster entry's keys, and kubectl's own word for its file (SSH-250).
  "context", "namespace", "selector", "workload", "kubeconfig",
  // PuTTY's registry key, as the registry editor shows it (SSH-70).
  "putty", "hkey_current_user", "software", "simontatham", "sessions",
  // A registry export's own first line, and the formats' words (SSH-70).
  "registry", "version", "regedit", "dword", "winsshterm",
  // Words Spanish writes the same.
  "control", "editor", "panel", "personal", "terminal", "variable", "variables",
]);

/** The words of a line, its values taken out first. */
function words(line, values) {
  for (const value of [...values].sort((a, b) => b.length - a.length)) line = line.replaceAll(value, " ");
  return new Set(line.toLowerCase().match(/[0-9]*[a-zñáéíóúü_']{4,}/g) ?? []);
}

function checkAll(cases, say, label) {
  const en = translator("en");
  const es = translator("es");
  for (const [item, kept] of cases) {
    const lines = {};
    for (const locale of LOCALES) {
      const line = say(translator(locale), item);
      assert.ok(!line.includes("{{"), `${locale} ${label} ${item.kind}: ${line}`);
      for (const value of kept) assert.ok(line.includes(value), `${locale} ${item.kind}: ${value} in ${line}`);
      lines[locale] = line;
    }
    // The Spanish line has none of the English line's own words left: only values and names.
    const values = Object.values(item).flatMap((value) => (typeof value === "string" ? [value] : []));
    const english = words(say(en, item), [...kept, ...values]);
    for (const word of words(say(es, item), [...kept, ...values])) {
      assert.ok(!english.has(word) || SHARED.has(word), `es ${label} ${item.kind}: "${word}" in ${lines.es}`);
    }
  }
}

test("every reason's kind has an example here", () => {
  const listed = new Set(reasons.map(([reason]) => reason.kind));
  for (const kind of kindsOf("ReasonItem_Serialize")) assert.ok(listed.has(kind), `no example of ${kind}`);
  const settingKinds = new Set(settings.map(([problem]) => problem.kind));
  for (const kind of kindsOf("SettingProblemItem")) {
    if (kind === "noKey" || kind === "modifiers" || kind === "notAKey" || kind === "needsCtrlOrAlt") continue;
    assert.ok(settingKinds.has(kind), `no example of ${kind}`);
  }
});

test("every reason reads whole in English and Spanish, with its values as they came", () => {
  checkAll(reasons, (t, reason) => sayText(t, reasonSaid(reason)), "reason");
});

test("every setting's problem reads whole in each language, with the setting and its value", () => {
  checkAll(settings, (t, problem) => sayText(t, settingProblemSaid(problem)), "setting");
  for (const locale of LOCALES) {
    const line = sayText(translator(locale), errorDetail({ kind: "invalidSetting", field: "terminal.font_size", reason: { kind: "fontSize", found: 99 } }));
    assert.ok(line.startsWith("terminal.font_size: "), `${locale}: ${line}`);
    assert.ok(line.includes("99"), `${locale}: ${line}`);
  }
});

test("each command's error that carries a reason says it, with no English left in Spanish", () => {
  const reason = { kind: "keyWrongPassphrase", path: "/h/.ssh/id_ed25519" };
  const kinds = ["unreadable", "notSaved", "notDeleted", "notOpened", "notTested", "folderNotOpened", "trustNotRecorded", "transferNotDone", "keyNotLoaded", "filesFailed"];
  for (const kind of kinds) {
    assert.deepEqual(errorDetail({ kind, reason }), reasonSaid(reason), kind);
  }
  assert.equal(
    sayText(translator("en"), errorDetail({ kind: "notSaved", reason: { kind: "profileInUse", name: "bastion", servers: ["web", "db"] } })),
    "the network profile bastion is the route of web, db. Change their route first.",
  );
  assert.equal(
    sayText(translator("es"), errorDetail({ kind: "notSaved", reason: { kind: "profileInUse", name: "bastion", servers: ["web", "db"] } })),
    "el perfil de red bastion es la ruta de web, db. Cambia antes su ruta.",
  );
});

/** The kinds of a union of plain strings, such as `"a" | "b"`. */
function namesOf(type) {
  const bindings = readFileSync(resolve(import.meta.dirname, "../src/bindings.ts"), "utf8");
  const start = bindings.indexOf(`export type ${type} =`);
  assert.ok(start >= 0, type);
  const line = bindings.slice(start, bindings.indexOf("\n", start));
  return new Set([...line.matchAll(/"(\w+)"/g)].map((match) => match[1]));
}

test("every kind of a failure's or a file's typed problem has its text in each language", () => {
  // [the generated type, its texts' key, the kinds worded by another key]
  const unions = [
    ["KeyFailureItem", "session.failure.key", []],
    ["CertificateFailureItem", "session.failure.certificate", []],
    ["HostLineFailureItem", "session.failure.hostLine", []],
    ["ChannelAskedItem", "session.failure.asked", []],
    ["ChannelStepItem", "session.failure.step", []],
    ["HopFailureItem", "session.failure.hopProblem", []],
    ["RouteFailureItem", "session.failure.routeProblem", []],
    ["HopCommandItem", "session.failure.hopCommand", []],
    ["ConnectFailureItem", "session.failure.connectProblem", []],
    ["SecretWhoseItem", "session.failure.whose", []],
    ["KeychainFailureItem", "session.failure.keychain", []],
    ["ProgramHowItem", "session.failure.programHow", []],
    ["SecretFailureItem", "session.failure.secret", []],
    ["ProgramMissingItem", "session.failure.programMissing", []],
    ["ArgumentProblemItem", "session.failure.argument", []],
    ["KubectlMissingItem", "errors.reason.kubectlWhy", ["missing"]],
    ["WebPathProblemItem", "errors.invalid.webPath", []],
    ["TunnelProblemItem", "errors.invalid.tunnel", []],
    ["RouteProblemItem", "errors.invalid.route", []],
    ["ServerProblemItem", "errors.invalid.server", ["tunnel", "sectionNotForLocal"]],
    ["ProfileTextItem", "errors.invalid.profileText", []],
    ["VariableErrorItem", "errors.invalid.variableError", []],
    ["VariableProblemItem", "errors.invalid.variable", []],
    ["InvalidConnectionItem", "errors.invalid.connection", []],
    ["InvalidClusterItem", "errors.invalid.clusterEntry", []],
    ["ClusterProblemItem", "errors.invalid.cluster", ["noSuchServer"]],
    ["InvalidProfileItem", "errors.invalid.profile", []],
    ["ProfileProblemItem", "errors.invalid.profileProblem", ["before"]],
    ["BeforeProblemItem", "errors.invalid.beforeProblem", []],
    ["ToolArgumentItem", "errors.invalid.toolArgument", []],
    ["ToolsProblemItem", "errors.invalid.tools", []],
    ["SchemeProblemItem", "errors.invalid.scheme", []],
    ["SnippetProblemItem", "errors.invalid.snippet", []],
  ];
  const names = [
    ["AlgorithmItem", "session.failure.algorithm"],
    ["SecretProgramItem", "session.failure.secretProgram"],
    ["SecretReferenceProblemItem", "errors.invalid.secretReference"],
    ["ProfileValueItem", "errors.invalid.profileValue"],
    ["BeforeTextItem", "errors.invalid.beforeText"],
    ["SectionItem", "errors.invalid.server.sectionNotForLocal"],
    ["LegacySwitchItem", "session.failure.connectProblem.noCommonAlgorithmLegacy"],
  ];
  const keys = [
    ...unions.flatMap(([type, prefix, elsewhere]) =>
      [...kindsOf(type)].filter((kind) => !elsewhere.includes(kind)).map((kind) => `${prefix}.${kind}`),
    ),
    ...names.flatMap(([type, prefix]) => [...namesOf(type)].map((name) => `${prefix}.${name}`)),
  ];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const key of keys) assert.ok(texts[key], `${locale}: ${key}`);
  }
});
