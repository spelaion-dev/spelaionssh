// Files dropped on a terminal (SSH-150, FILE-10), the logic that needs no window: they are
// uploaded through the session's server's files to the directory its shell reported, never
// typed into the shell.

/** What a drop on a terminal does, known while the files are over it. */
export type DropPlan =
  /** The session has no files (Telnet, a local shell, this machine's container): nothing. */
  | { readonly kind: "noFiles" }
  /** Uploaded to the directory the shell last reported. */
  | { readonly kind: "to"; readonly folder: string }
  /** The shell has reported nothing: the drop asks where. */
  | { readonly kind: "ask" };

export function dropPlan(hasFiles: boolean, directory: string | null): DropPlan {
  if (!hasFiles) return { kind: "noFiles" };
  return directory === null ? { kind: "ask" } : { kind: "to", folder: directory };
}

/** Where the "where to" question starts: the explorer's folder when it is open, else the home
 *  folder. */
export function askStart(explorerFolder: string | null, home: string): string {
  return explorerFolder ?? home;
}

/** The folder typed in the "where to" question, if it names one: one absolute path (or `~`,
 *  the home folder, and a path under it), with no control character. Trailing slashes are
 *  left off, except the root's. */
export function typedFolder(text: string, home: string): string | null {
  const trimmed = text.trim();
  if (trimmed === "" || [...trimmed].some((c) => c < " " || c === "\u007f")) return null;
  let path: string;
  if (trimmed === "~") path = home;
  else if (trimmed.startsWith("~/")) path = `${home.replace(/\/+$/, "")}/${trimmed.slice(2)}`;
  else if (trimmed.startsWith("/")) path = trimmed;
  else return null;
  const kept = path.replace(/\/+$/, "");
  return kept === "" ? "/" : kept;
}
