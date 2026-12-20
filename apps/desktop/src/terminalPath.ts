// What a terminal says of paths (SSH-58, FILE-7): the directory its shell reports (OSC 7), a
// path selected in it or pasted in the explorer's path bar, and a relative one resolved from the
// directory the shell last reported. All of it is text from a server: it is only ever a path
// the explorer gives the file client (`filesLocate`), never typed into a shell or run.
import type { SnippetShellItem } from "./bindings.ts";
import { joined } from "./explorer.ts";

/** The longest path taken: a longer text is not a path someone selected. */
export const LONGEST_PATH = 4096;

/** The directory an OSC 7 report names (`file://host/path`), its `%XX` escapes decoded as
 *  UTF-8; `null` when it is not one: another scheme, no absolute path, escapes that are not
 *  UTF-8, a control character. The host is not checked: the shell names its own machine. */
export function reportedDirectory(data: string): string | null {
  const match = /^file:\/\/[^/]*(\/.*)$/is.exec(data);
  if (!match) return null;
  const path = decoded(match[1] ?? "");
  return path !== null && usable(path) ? path : null;
}

/** `text` with each `%XX` escape as the byte it stands for, read as UTF-8; anything else stays
 *  as it is, so a shell that does not escape its path (the `sh` snippet) is read too. */
function decoded(text: string): string | null {
  const encoder = new TextEncoder();
  const bytes: number[] = [];
  for (let at = 0; at < text.length; ) {
    const hex = text.slice(at + 1, at + 3);
    if (text[at] === "%" && /^[0-9A-Fa-f]{2}$/.test(hex)) {
      bytes.push(Number.parseInt(hex, 16));
      at += 3;
    } else {
      const character = String.fromCodePoint(text.codePointAt(at) ?? 0);
      bytes.push(...encoder.encode(character));
      at += character.length;
    }
  }
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array(bytes));
  } catch {
    return null;
  }
}

/** Not empty, not too long, and no control character (a line break among them). */
function usable(path: string): boolean {
  return path.length > 0 && path.length <= LONGEST_PATH && !/[\u0000-\u001f\u007f]/.test(path);
}

/** Text selected in a terminal or pasted, as a path: without the spaces and line ends around
 *  it; `null` when nothing is left, it is more than one line or holds another control
 *  character, or it is too long to be a path. */
export function textAsPath(text: string): string | null {
  const trimmed = text.trim();
  return usable(trimmed) ? trimmed : null;
}

/** `path` as the file client takes it: `~` is the home folder (`.`) and `~/x` is `x` in it; a
 *  relative path is taken from `directory`, the one the shell last reported, else from `start`,
 *  the folder the explorer opened in (where the shell started); an absolute one stays. */
export function resolvedPath(path: string, directory: string | null, start: string): string {
  if (path === "~") return ".";
  if (path.startsWith("~/")) return path.slice(2) === "" ? "." : path.slice(2);
  if (path.startsWith("/")) return path;
  return joined(directory ?? start, path);
}

/** The shells the follow-the-terminal snippet is given for; the snippet itself, its startup
 *  file and what adding it appends are the core's (`commands.followSnippet`, SSH-279). */
export const SNIPPET_SHELLS: readonly SnippetShellItem[] = ["bash", "zsh", "sh"];
