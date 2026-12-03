// "Import from OpenSSH…"'s logic that needs no window (SSH-167, CONN-7): what the preview says
// of each server, profile and line not imported, and of what was written. The configuration
// reads the file and writes the servers; nothing here decides what is imported.
import type { ImportNoteItem_Serialize as ImportNoteItem, ImportPreviewItem_Serialize, ImportServerItem_Serialize as ImportServerItem, ImportWrittenItem } from "./bindings";

/** A text with its translation key and values. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `import.${key}`, values };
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
  return server.profile === null
    ? text("server", { id: server.id, line: String(server.line), target })
    : text("serverVia", { id: server.id, line: String(server.line), target, profile: server.profile });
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
    text("written", { count: String(done.written.length) }),
    ...done.kept.map((path) => text("kept", { path })),
    ...done.failed.map((failed) => text("failed", { path: failed.path, message: failed.message })),
  ];
}
