// The keys and agents page's logic that needs no window (SSH-135, SSH-164): which texts each key
// and agent shows, which agents a key may be loaded into, what each key offers, and the checks
// and questions of making, changing, converting and installing a key, and the key generator's
// choices (SSH-265).
import type {
  AgentItem,
  AgentKindItem,
  ConnectionItem_Serialize,
  ConnectionTree_Serialize,
  EnvironmentNameItem,
  KeyCurveItem,
  KeyFileFormatItem,
  KeyFormatsItem,
  KeyItem,
  KeyKindItem,
  PublicFormatItem,
} from "./bindings";

/** A text and its values, translated by the page. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `keys.${key}`, values };
}

/** An agent's name, as the person knows it. */
export function agentName(kind: AgentKindItem): Text {
  switch (kind) {
    case "sshAgent":
      return text("agent.sshAgent");
    case "openSsh":
      return text("agent.openSsh");
    case "pageant":
      return text("agent.pageant");
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** What an agent's line says: running with how many keys, not running, or not answering. */
export function agentStatus(agent: AgentItem): Text {
  const state = agent.state;
  switch (state.state) {
    case "answering":
      return text("agentAnswering", { count: String(state.keys.length) });
    case "notRunning":
      return text("agentNotRunning", { why: state.why });
    case "failed":
      return text("agentFailed", { message: state.message });
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** What a key's line says of its file: its algorithm and fingerprint, or why there is none. */
export function keyFileText(key: KeyItem): Text {
  const file = key.file;
  switch (file.kind) {
    case "read":
      return text("fingerprint", { algorithm: file.algorithm, fingerprint: file.fingerprint });
    case "missing":
      return text("missing");
    case "unreadable":
      return text("unreadable");
    default: {
      const unknown: never = file;
      return unknown;
    }
  }
}

/** A key's type and size, shown beside its name ("Ed25519", "ECDSA P-384", "RSA 3072"), once its
 *  file reads. */
export function keyTypeOf(key: KeyItem): string | null {
  return key.file.kind === "read" ? key.file.keyType : null;
}

/** Who uses a key: the servers that name it, the default keys, or nobody. */
export function keyUseText(key: KeyItem): Text {
  if (key.servers.length > 0) return text("usedBy", { names: key.servers.join(", ") });
  return key.default ? text("default") : text("unused");
}

/** The agents a key may be loaded into: those that answer and do not hold it already. A key
 *  whose file is missing is loaded into none, and a post-quantum hybrid key never into Pageant,
 *  which cannot hold one (ADR-029). */
export function loadableInto(key: KeyItem, agents: readonly AgentItem[]): AgentKindItem[] {
  if (key.file.kind === "missing") return [];
  const hybrid = isHybrid(key);
  return agents
    .filter((agent) => agent.state.state === "answering" && !key.inAgents.includes(agent.kind))
    .filter((agent) => !(hybrid && agent.kind === "pageant"))
    .map((agent) => agent.kind);
}

/** A post-quantum hybrid key (ADR-029), as the core says once its file reads. */
export function isHybrid(key: KeyItem): boolean {
  return key.file.kind === "read" && key.file.hybrid;
}

/** Why a post-quantum hybrid key is not offered to Pageant or KeePassXC, said beside one. */
export const HYBRID_AGENTS: Text = text("hybridAgents");

/** When no agent answers, how to start the system's own: the app starts and installs none. */
export function noAgentHelp(agents: readonly AgentItem[]): Text | null {
  if (agents.some((agent) => agent.state.state === "answering")) return null;
  return agents.some((agent) => agent.kind === "sshAgent") ? text("noAgentUnix") : text("noAgentWindows");
}

/** A PuTTY key file: it is saved as OpenSSH, not changed in place. */
export function isPpk(path: string): boolean {
  return /\.ppk$/i.test(path.trim());
}

/** What a key offers beside loading it (SSH-164): its public half once its file reads. */
export type KeyActions = { readonly copy: boolean; readonly changePassphrase: boolean; readonly saveAsOpenSsh: boolean; readonly install: boolean };

export function keyActions(key: KeyItem): KeyActions {
  const read = key.file.kind === "read";
  const ppk = isPpk(key.path);
  return { copy: read, changePassphrase: read && !ppk, saveAsOpenSsh: read && ppk, install: read };
}

/** Where "Save as OpenSSH…" proposes to write a `.ppk` key: the same path without `.ppk`. */
export function openSshPathFor(ppk: string): string {
  const trimmed = ppk.trim();
  const stem = trimmed.replace(/\.ppk$/i, "");
  return stem === "" || stem === trimmed || /[\\/]$/.test(stem) ? `${trimmed}_openssh` : stem;
}

/** Why a new passphrase cannot be used, or `null`: none is a choice of its own, and a
 *  passphrase must be typed twice the same. */
export function passphraseProblem(first: string, second: string, none: boolean): Text | null {
  if (none) return null;
  if (first === "") return text("passphraseEmpty");
  if (first !== second) return text("passphraseMismatch");
  return null;
}

/** A variable's name, as `user.toml` and `${user.name}` take it. */
export function validVariableName(name: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_.-]*$/.test(name.trim());
}

/** The servers a key can be installed on: SSH servers that load, by name. */
export function installTargets(tree: ConnectionTree_Serialize, locale: string): ConnectionItem_Serialize[] {
  const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true });
  return tree.connections
    .filter((item) => item.listing.kind === "server" && item.listing.protocol === "ssh")
    .sort((a, b) => collator.compare(serverName(a), serverName(b)));
}

function serverName(item: ConnectionItem_Serialize): string {
  return item.listing.kind === "server" ? item.listing.name : item.key.id;
}

/** The questions before installing a key on a server, in order: the first names the server and
 *  the account; a server of a guarded environment type asks a second time, naming it
 *  (ADR-017) by its name as `typeName` words it. */
export function installQuestions(
  file: string,
  server: ConnectionItem_Serialize,
  typeName: (name: EnvironmentNameItem) => string,
): Text[] {
  const listing = server.listing;
  const name = serverName(server);
  const account = listing.kind === "server" ? listing.user : null;
  const first =
    account === null || account === ""
      ? text("installAskNoUser", { file, server: name })
      : text("installAsk", { file, server: name, account });
  const environment = listing.kind === "server" ? listing.environment : null;
  if (environment?.kind === "type" && environment.guarded) {
    return [first, text("installAskGuarded", { server: name, environment: typeName(environment.name) })];
  }
  return [first];
}

// ------------------------------------------------------------------- the key generator (SSH-265)

/** The key types offered, in order: Ed25519 first, the default and the one recommended; the
 *  post-quantum hybrid key beside it (ADR-029), offered and never the default. */
export const KEY_TYPES = ["ed25519", "mldsa44Ed25519", "ecdsa", "rsa"] as const;
export type KeyTypeChoice = (typeof KEY_TYPES)[number];

/** An ECDSA key's curves, in order. */
export const CURVES: readonly KeyCurveItem[] = ["p256", "p384", "p521"];

/** What the generator starts with: Ed25519; P-256 when ECDSA is chosen, 3072 bits for RSA. */
export type KeyChoice = { readonly type: KeyTypeChoice; readonly curve: KeyCurveItem; readonly bits: number };
export const DEFAULT_CHOICE: KeyChoice = { type: "ed25519", curve: "p256", bits: 3072 };

/** The kind of key the core makes for a choice. */
export function keyKindOf(choice: KeyChoice): KeyKindItem {
  switch (choice.type) {
    case "ed25519":
      return { kind: "ed25519" };
    case "ecdsa":
      return { kind: "ecdsa", curve: choice.curve };
    case "rsa":
      return { kind: "rsa", bits: choice.bits };
    case "mldsa44Ed25519":
      return { kind: "mldsa44Ed25519" };
    default: {
      const unknown: never = choice.type;
      return unknown;
    }
  }
}

/** Whether a type's key can be saved as PuTTY's `.ppk`: a post-quantum hybrid key cannot, as
 *  PuTTY has no such key. */
export function offersPpk(type: KeyTypeChoice): boolean {
  switch (type) {
    case "ed25519":
    case "ecdsa":
    case "rsa":
      return true;
    case "mldsa44Ed25519":
      return false;
    default: {
      const unknown: never = type;
      return unknown;
    }
  }
}

/** The formats a key of `type` is saved as: those chosen, without `.ppk` where it is not
 *  offered. */
export function formatsFor(type: KeyTypeChoice, formats: KeyFormatsItem): KeyFormatsItem {
  return offersPpk(type) ? formats : { ...formats, ppk: false };
}

/** A type's name and its one-line explanation. */
export function keyTypeTexts(type: KeyTypeChoice): { readonly name: Text; readonly help: Text } {
  return { name: text(`type.${type}`), help: text(`type.${type}Help`) };
}

/** A curve as the person reads it. */
export function curveName(curve: KeyCurveItem): string {
  switch (curve) {
    case "p256":
      return "P-256";
    case "p384":
      return "P-384";
    case "p521":
      return "P-521";
    default: {
      const unknown: never = curve;
      return unknown;
    }
  }
}

/** The name a new key's file is proposed under, by its type, as `ssh-keygen` names them. */
export function keyFileStem(type: KeyTypeChoice): string {
  switch (type) {
    case "ed25519":
      return "id_ed25519";
    case "ecdsa":
      return "id_ecdsa";
    case "rsa":
      return "id_rsa";
    case "mldsa44Ed25519":
      return "id_mldsa44_ed25519";
    default: {
      const unknown: never = type;
      return unknown;
    }
  }
}

/** The formats saved by default: the private key and its public line, both OpenSSH. */
export const DEFAULT_FORMATS: KeyFormatsItem = { openssh: true, ppk: false, publicOpenssh: true, publicRfc4716: false };

/** The files a new key at `path` is written as, in order. */
export function keyFilesFor(path: string, formats: KeyFormatsItem): string[] {
  const at = path.trim();
  const files: string[] = [];
  if (formats.openssh) files.push(at);
  if (formats.ppk) files.push(`${at}.ppk`);
  if (formats.publicOpenssh) files.push(`${at}.pub`);
  if (formats.publicRfc4716) files.push(`${at}.rfc4716.pub`);
  return files;
}

/** Why the formats cannot be saved, or `null`: a key with no private file would be lost. */
export function formatsProblem(formats: KeyFormatsItem): Text | null {
  return formats.openssh || formats.ppk ? null : text("formatsNoPrivate");
}

/** Why a new key's passphrase cannot be used, or `null`. Two empty fields are no passphrase,
 *  which the person must have confirmed, having been told what it means. */
export function newPassphraseProblem(first: string, second: string, noneConfirmed: boolean): Text | null {
  if (first === "" && second === "") return noneConfirmed ? null : text("noPassphraseConfirmNeeded");
  if (first !== second) return text("passphraseMismatch");
  return null;
}

/** An advanced setting typed as text: a whole number from `min` to `max`, or why not. An empty
 *  field is `null` where it may be empty (the passes PuTTY chooses itself). */
export type Setting = { readonly ok: true; readonly value: number | null } | { readonly ok: false; readonly problem: Text };

export function settingOf(typed: string, min: number, max: number, mayBeEmpty: boolean): Setting {
  const trimmed = typed.trim();
  if (trimmed === "" && mayBeEmpty) return { ok: true, value: null };
  if (!/^\d+$/.test(trimmed)) return { ok: false, problem: text("settingNumber", { min: String(min), max: String(max) }) };
  const value = Number(trimmed);
  if (value < min || value > max) return { ok: false, problem: text("settingNumber", { min: String(min), max: String(max) }) };
  return { ok: true, value };
}

/** Where a new key's file is proposed again when its type changes: only when the path is still
 *  the one proposed before, never over what the person typed. */
export function pathAfterTypeChange(current: string, proposedBefore: string, proposedNow: string): string {
  return current === proposedBefore || current.trim() === "" ? proposedNow : current;
}

/** Where "Save as PuTTY…" proposes to write a key: the same path with `.ppk`. */
export function ppkPathFor(path: string): string {
  const trimmed = path.trim();
  return /\.ppk$/i.test(trimmed) ? `${trimmed.replace(/\.ppk$/i, "")}_converted.ppk` : `${trimmed}.ppk`;
}

/** Where "Save public key as…" proposes to write it, by its format. */
export function publicPathFor(path: string, format: PublicFormatItem): string {
  const stem = path.trim().replace(/\.ppk$/i, "");
  switch (format) {
    case "openSsh":
      return `${stem}.pub`;
    case "rfc4716":
      return `${stem}.rfc4716.pub`;
    default: {
      const unknown: never = format;
      return unknown;
    }
  }
}

/** What a loaded key offers, by its format: an OpenSSH or PuTTY key changes its comment and its
 *  passphrase in its own format; a PEM or PKCS#8 key holds no comment, and a new passphrase
 *  would rewrite it as OpenSSH, which "Save as OpenSSH…" does without touching it; each is
 *  saved in the formats it is not in, but a post-quantum hybrid key never as PuTTY's. */
export type LoadedActions = { readonly changeComment: boolean; readonly changePassphrase: boolean; readonly saveAsOpenSsh: boolean; readonly saveAsPpk: boolean };

export function loadedActions(format: KeyFileFormatItem, hybrid: boolean): LoadedActions {
  switch (format) {
    case "openSsh":
      return { changeComment: true, changePassphrase: true, saveAsOpenSsh: false, saveAsPpk: !hybrid };
    case "ppk":
      return { changeComment: true, changePassphrase: true, saveAsOpenSsh: true, saveAsPpk: false };
    case "other":
      return { changeComment: false, changePassphrase: false, saveAsOpenSsh: true, saveAsPpk: !hybrid };
    default: {
      const unknown: never = format;
      return unknown;
    }
  }
}
