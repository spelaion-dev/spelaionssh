// "Import from OpenSSH…", "…PuTTY…" and "…WinSSHTerm…"'s logic that needs no window (CONN-7,
// SSH-167, SSH-70): what each source's dialog is called, and what the preview says of each
// server, profile and line not imported, and of what was written. The configuration reads the
// source and writes the servers; nothing here decides what is imported.
import type {
  CommandError_Serialize as CommandError,
  IdProblemItem,
  ImportForwardProblemItem,
  ImportNoteItem_Serialize as ImportNoteItem,
  ImportPathProblemItem,
  ImportPreviewItem_Serialize,
  ImportProblemItem,
  ImportProxyProblemItem,
  ImportServerItem_Serialize as ImportServerItem,
  ImportSourceItem,
  ImportWrittenItem_Serialize as ImportWrittenItem,
  JumpProblemItem,
  NoteReasonItem,
  OpensshBlockItem,
  PuttySettingItem,
  RegistryLineItem,
} from "./bindings";
import { clearedAtPaths } from "./left.ts";
import type { StateText } from "./sessionState.ts";

/** A text with its translation key and values. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `import.${key}`, values };
}

/** Every source, in the menu's order. */
export const IMPORT_SOURCES: readonly ImportSourceItem[] = ["openssh", "putty", "winsshterm"];

/** The key of one of a source's own texts: `menu`, `title`, `file`, `fileHelp`, `filePlaceholder`. */
export function sourceKey(source: ImportSourceItem, part: "menu" | "title" | "file" | "fileHelp" | "filePlaceholder"): string {
  return `import.sources.${source}.${part}`;
}

/** How many servers and profiles the file gives. */
export function previewSummary(preview: ImportPreviewItem_Serialize): Text {
  if (preview.servers.length === 0) return text("nothing", { file: preview.file });
  return text("found", { file: preview.file, servers: String(preview.servers.length), profiles: String(preview.profiles.length) });
}

/** Where a server goes: `user@host:port`, and the profile it goes through. */
export function serverText(server: ImportServerItem): Text {
  const user = server.user ? `${server.user}@` : "";
  const port = server.port === null ? "" : `:${server.port}`;
  const target = `${user}${server.host}${port}`;
  const via = server.profile === null ? {} : { profile: server.profile };
  const key = `server${server.line === null ? "" : "Line"}${server.profile === null ? "" : "Via"}`;
  return text(key, { id: server.id, ...(server.line === null ? {} : { line: String(server.line) }), target, ...via });
}

/** An id's problem, as the caller words it (`idProblemSaid`, which other texts share). */
export type IdSaid = (problem: IdProblemItem) => StateText;

/** A command's error, as the caller words it (`errorDetail`). */
export type ErrorSaid = (error: CommandError) => StateText;

/** A line of the report (SSH-248): its line and host when it has them, and why, in the
 *  interface's language with the source's words as it wrote them. */
export function noteText(note: ImportNoteItem, id: IdSaid): StateText {
  const lists = { reason: [noteReasonText(note.reason, id)] };
  if (note.line !== null && note.host !== null) return { ...text("noteLineHost", { line: String(note.line), host: note.host }), lists };
  if (note.line !== null) return { ...text("noteLine", { line: String(note.line) }), lists };
  if (note.host !== null) return { ...text("noteHost", { host: note.host }), lists };
  return { ...text("note"), lists };
}

/** What writing did, as sentences: how many were written, then each file kept or not written,
 *  with why as `error` words a command's error. */
export function writtenTexts(done: ImportWrittenItem, error: ErrorSaid): StateText[] {
  return [
    text("written", { count: String(done.written.length), folder: done.folder }),
    ...done.kept.map((path) => text("kept", { path })),
    ...done.failed.map((failed) => ({ ...text("failed", { path: failed.path }), lists: { why: [error(failed.error)] } })),
    ...clearedAtPaths(done.cleared),
    ...(done.passwordsLeft.length > 0 ? [text("passwordsLeft", { entries: done.passwordsLeft.join(", ") })] : []),
  ];
}

/** Why something of a source is not imported (SSH-248). Every value is the source's, as it
 *  wrote it. */
export function noteReasonText(reason: NoteReasonItem, id: IdSaid): StateText {
  const key = `reason.${reason.kind}`;
  switch (reason.kind) {
    case "quoteNotClosed":
    case "matchBlock":
    case "noHost":
    case "defaultSettings":
    case "proxyPassword":
    case "socks4ProxyPassword":
    case "sshProxyPassword":
    case "telnetUser":
    case "packetLog":
    case "storedPassword":
    case "nodeContents":
      return text(key);
    case "include":
      return text(key, { files: reason.files });
    case "hostNameToken":
    case "userToken":
    case "identityAgent":
    case "notAPort":
    case "x11":
      return text(key, { value: reason.value });
    case "onlyFirst":
    case "notANumber":
    case "notYesOrNo":
      return text(key, { keyword: reason.keyword, value: reason.value });
    case "path":
      return { ...text(key, { keyword: reason.keyword, value: reason.value }), lists: { problem: [pathProblemText(reason.problem)] } };
    case "noHostMatched":
      return text(key, { patterns: reason.patterns });
    case "runsAProgram":
    case "noField":
      return { ...text(key, { written: reason.written }), lists: { block: [blockText(reason.block)] } };
    case "proxyCommand":
      return text(key, { command: reason.command });
    case "proxyJump":
      return { ...text(key, { value: reason.value }), lists: { problem: [jumpText(reason.problem)] } };
    case "invalidId":
      return { ...text(key, { id: reason.id }), lists: { problem: [id(reason.problem)] } };
    case "hostIdTaken":
    case "sessionIdTaken":
    case "connectionIdTaken":
    case "renamed":
      return text(key, { id: reason.id });
    case "proxy":
      return { ...text(key), lists: { problem: [proxyText(reason.problem)] } };
    case "jumpSession":
      return { ...text(key, { session: reason.session }), lists: { problem: [proxyText(reason.problem)] } };
    case "deletesKey":
    case "insideSession":
    case "notASession":
      return text(key, { key: reason.key });
    case "otherProtocol":
    case "filesProtocol":
      return text(key, { protocol: reason.protocol });
    case "codePage":
      return text(key, { page: reason.page });
    case "sessionLog":
      return text(key, { file: reason.file });
    case "forward":
      return { ...text(key, { key: reason.key, value: reason.value }), lists: { problem: [forwardText(reason.problem)] } };
    case "setting":
      return settingText(reason.setting);
    case "otherSettings":
      return text(key, { count: String(reason.count) });
    case "notANode":
      return text(key, { tag: reason.tag });
    case "nodeType":
      return text(key, { written: reason.written });
    case "launchTool":
      return text(key, { tool: reason.tool });
    case "unknownAttributes":
      return { ...text(key), lists: { names: reason.names.map((name) => ({ key: "errors.asGiven", values: { detail: name } })) } };
    case "version":
      return text(key, { version: reason.version });
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}

function blockText(block: OpensshBlockItem): StateText {
  const key = `reason.block.${block.kind}`;
  switch (block.kind) {
    case "global":
      return text(key);
    case "host":
      return text(key, { patterns: block.patterns });
    default: {
      const unknown: never = block;
      return unknown;
    }
  }
}

function pathProblemText(problem: ImportPathProblemItem): StateText {
  switch (problem) {
    case "environmentVariable":
    case "token":
      return text(`reason.pathProblem.${problem}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function jumpText(problem: JumpProblemItem): StateText {
  const key = `reason.jump.${problem.kind}`;
  switch (problem.kind) {
    case "notAJump":
      return text(key, { spec: problem.spec });
    case "circle":
    case "proxyCommand":
      return text(key, { name: problem.name });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function proxyText(problem: ImportProxyProblemItem): StateText {
  const key = `reason.proxyProblem.${problem.kind}`;
  switch (problem.kind) {
    case "telnet":
    case "sshCommand":
    case "noHost":
    case "sshProxyNoHost":
    case "jumpServerNoHost":
      return text(key);
    case "localCommand":
      return text(key, { command: problem.command });
    case "unknownMethod":
      return text(key, { number: String(problem.number) });
    case "unknownType":
      return text(key, { written: problem.written });
    case "sessionNoHost":
    case "circle":
      return text(key, { session: problem.session });
    case "sessionNotSsh":
      return text(key, { session: problem.session, protocol: problem.protocol });
    case "tooManyJumps":
      return text(key, { most: String(problem.most) });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function forwardText(problem: ImportForwardProblemItem): StateText {
  const key = `reason.forwardProblem.${problem.kind}`;
  switch (problem.kind) {
    case "notAForward":
      return text(key);
    case "listensOn":
      return text(key, { address: problem.address });
    case "notAPort":
      return text(key, { port: problem.port });
    case "notHostPort":
    case "noHost":
      return text(key, { destination: problem.destination });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function settingText(setting: PuttySettingItem): StateText {
  switch (setting) {
    case "remoteCommand":
    case "compression":
    case "tcpKeepalives":
    case "localUserName":
    case "userNameFromEnvironment":
    case "manualHostKeys":
    case "proxyExcludeList":
    case "proxyLocalhost":
    case "proxyDns":
    case "noShell":
    case "noPty":
    case "gssapi":
    case "sshVersion":
      return text(`reason.setting.${setting}`);
    default: {
      const unknown: never = setting;
      return unknown;
    }
  }
}

/** Why a file is not what an import reads, as a text of the interface's language; what the
 *  system or the XML reader said stays as it was said. */
export function importProblemText(problem: ImportProblemItem): StateText {
  const key = `problem.${problem.kind}`;
  switch (problem.kind) {
    case "notARegistryExport":
      return text(key);
    case "registryLine":
      return { ...text(key, { line: String(problem.line) }), lists: { problem: [registryLineText(problem.problem)] } };
    case "unreadable":
    case "notXml":
      return text(key, { detail: problem.detail });
    case "notWinSshTerm":
      return text(key, { root: problem.root });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function registryLineText(problem: RegistryLineItem): StateText {
  const key = `problem.line.${problem.kind}`;
  switch (problem.kind) {
    case "notUtf16":
    case "notAValue":
      return text(key);
    case "keyNotClosed":
      return text(key, { text: problem.text });
    case "stringNotEnded":
    case "notADword":
      return text(key, { name: problem.name });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}
