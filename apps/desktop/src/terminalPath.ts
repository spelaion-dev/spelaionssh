// What a terminal says of paths (SSH-58, FILE-7): the directory its shell reports (OSC 7), a
// path selected in it or pasted in the explorer's path bar, and a relative one resolved from the
// directory the shell last reported. All of it is text from a server: it is only ever a path
// the explorer gives the file client (`filesLocate`), never typed into a shell or run.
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

/** The shells a snippet is given for. */
export const SNIPPET_SHELLS = ["bash", "zsh", "sh"] as const;
export type SnippetShell = (typeof SNIPPET_SHELLS)[number];

/** What a person adds to their shell's startup file (`~/.bashrc`, `~/.zshrc`, `~/.profile` or
 *  `$ENV`) so that it reports its directory before each prompt: OSC 7, its path escaped as a
 *  URL's (bash, zsh) or as it is (sh: BusyBox ash, ksh). Checked in bash 5, zsh 5 and BusyBox
 *  ash with a name holding a space, a quote, a `%` and a letter outside ASCII. */
export function snippet(shell: SnippetShell): string {
  switch (shell) {
    case "bash":
      return [
        "__spelaion_cwd() {",
        "  local LC_ALL=C path=$PWD encoded= c i",
        "  for ((i = 0; i < ${#path}; i++)); do",
        "    c=${path:i:1}",
        "    case $c in",
        "      [-/._~A-Za-z0-9]) encoded+=$c ;;",
        "      *) printf -v c %d \"'$c\"; printf -v c '%%%02X' $(( c & 255 )); encoded+=$c ;;",
        "    esac",
        "  done",
        "  printf '\\033]7;file://%s%s\\007' \"$HOSTNAME\" \"$encoded\"",
        "}",
        'PROMPT_COMMAND="__spelaion_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"',
      ].join("\n");
    case "zsh":
      return [
        "__spelaion_cwd() {",
        "  emulate -L zsh",
        "  local LC_ALL=C encoded= c",
        "  for c in ${(s::)PWD}; do",
        "    case $c in",
        "      [-/._~A-Za-z0-9]) encoded+=$c ;;",
        "      *) printf -v c %d \"'$c\"; printf -v c '%%%02X' $(( c & 255 )); encoded+=$c ;;",
        "    esac",
        "  done",
        "  printf '\\033]7;file://%s%s\\007' \"$HOST\" \"$encoded\"",
        "}",
        "autoload -Uz add-zsh-hook",
        "add-zsh-hook precmd __spelaion_cwd",
      ].join("\n");
    case "sh":
      return [
        "__spelaion_cwd() { printf '\\033]7;file://%s%s\\007' \"$(hostname)\" \"$PWD\"; }",
        "PS1='\\[$(__spelaion_cwd)\\]'\"$PS1\"",
      ].join("\n");
    default: {
      const unknown: never = shell;
      return unknown;
    }
  }
}
