// "Import from OpenSSH…", "…PuTTY…" and "…WinSSHTerm…"'s logic that needs no window (CONN-7,
// SSH-167, SSH-70): what each source's dialog is called, and what the preview says of each
// server, profile and line not imported, and of what was written. The configuration reads the
// source and writes the servers; nothing here decides what is imported.
import type { ImportNoteItem_Serialize as ImportNoteItem, ImportPreviewItem_Serialize, ImportProblemItem, ImportServerItem_Serialize as ImportServerItem, ImportSourceItem, ImportWrittenItem, RegistryLineItem } from "./bindings";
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

/** A line of the report: its line and host when it has them, and why it was not imported. */
export function noteText(note: ImportNoteItem): Text {
  if (note.line !== null && note.host !== null) return text("noteLineHost", { line: String(note.line), host: note.host, message: note.message });
  if (note.line !== null) return text("noteLine", { line: String(note.line), message: note.message });
  if (note.host !== null) return text("noteHost", { host: note.host, message: note.message });
  return text("note", { message: note.message });
}

/** What writing did, as sentences: how many were written, then each file kept or not written. */
export function writtenTexts(done: ImportWrittenItem): Text[] {
  return [
    text("written", { count: String(done.written.length), folder: done.folder }),
    ...done.kept.map((path) => text("kept", { path })),
    ...done.failed.map((failed) => text("failed", { path: failed.path, message: failed.message })),
  ];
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
