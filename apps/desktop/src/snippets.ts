// The snippets' logic that needs no window (SSH-73, WORK-9): the library searched by name, the
// keys a snippet may have, the sessions it goes to, and the form that edits one. The
// configuration reads and writes the files and checks every line, and decides which team
// folders' snippets may be offered (ADR-031); the core makes each session's line and sends it.
// Nothing here sends anything.
import type { TFunction } from "i18next";
import type {
  RefusedValueItem,
  ServerFieldItem,
  SnippetDraft,
  SnippetItem,
  SnippetSourceItem,
  TeamSnippetItem,
  ValueRefusalItem,
} from "./bindings";
import { type CommandId, isShortcut, RESERVED } from "./keymap.ts";

export type Snippet = SnippetItem;

/** A trusted team folder's snippet, as it was reviewed (ADR-031): it has no keys and no button. */
export type TeamSnippet = TeamSnippetItem;

/** A snippet offered to send: the person's own, or a team folder's. */
export type Offered = { readonly kind: "own"; readonly snippet: Snippet } | { readonly kind: "team"; readonly snippet: TeamSnippet };

/** What the core is told to send: the person's own line, or a team snippet by its key, whose
 *  line the core reads itself (the page never gives it a team's line). */
export function sourceOf(offered: Offered): SnippetSourceItem {
  switch (offered.kind) {
    case "own":
      return { kind: "own", line: offered.snippet.line };
    case "team":
      return { kind: "team", folder: offered.snippet.folder, id: offered.snippet.id };
    default: {
      const unknown: never = offered;
      return unknown;
    }
  }
}

/** One text that tells two offered snippets apart: their kind, their folder and their id. */
export function offeredKey(offered: Offered): string {
  switch (offered.kind) {
    case "own":
      return `own:${offered.snippet.id}`;
    case "team":
      return `team:${offered.snippet.folder}:${offered.snippet.id}`;
    default: {
      const unknown: never = offered;
      return unknown;
    }
  }
}

/** The person's snippets, then the team folders', each as offered. */
export function offeredAll(own: readonly Snippet[], team: readonly TeamSnippet[]): Offered[] {
  return [
    ...own.map((snippet): Offered => ({ kind: "own", snippet })),
    ...team.map((snippet): Offered => ({ kind: "team", snippet })),
  ];
}

/** Why `session`'s `field`, which the person did not write (a team folder's, a container's),
 *  cannot go into a line (SSH-238, SSH-245). The core decided it; this only words it. */
export function valueRefusalText(
  t: TFunction<"shell">,
  session: string,
  field: ServerFieldItem,
  reason: ValueRefusalItem,
): string {
  const why = ((): string => {
    switch (reason.kind) {
      case "empty":
        return t("shell:snippets.refusedEmpty");
      case "leadingDash":
        return t("shell:snippets.refusedDash");
      case "leadingAt":
        return t("shell:snippets.refusedAt");
      case "onlyDots":
        return t("shell:snippets.refusedDots");
      case "character":
        return t("shell:snippets.refusedCharacter", {
          code: `U+${reason.codePoint.toString(16).toUpperCase().padStart(4, "0")}`,
        });
      default: {
        const unknown: never = reason;
        return unknown;
      }
    }
  })();
  return t("shell:snippets.refusedValue", { session, variable: `\${server.${field}}`, why });
}

/** Why a snippet goes to no session (SSH-245): every chosen session whose value was refused. */
export function refusedSnippetText(t: TFunction<"shell">, refused: readonly RefusedValueItem[]): string {
  return t("shell:snippets.refused", {
    refused: refused.map((one) => valueRefusalText(t, one.name, one.field, one.reason)).join(" "),
  });
}

/** The snippets whose names hold every word typed, in the library's order. */
export function matching<T extends { readonly name: string }>(snippets: readonly T[], query: string): T[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter((word) => word !== "");
  return snippets.filter((snippet) => {
    const name = snippet.name.toLocaleLowerCase();
    return words.every((word) => name.includes(word));
  });
}

/** The offered snippets whose names hold every word typed, in order. */
export function matchingOffered(offered: readonly Offered[], query: string): Offered[] {
  const names = offered.map((one) => ({ name: one.snippet.name, one }));
  return matching(names, query).map(({ one }) => one);
}

/** Why a snippet cannot have `keys`: not a shortcut, the panes' or the search's, a command's,
 *  or another snippet's. `null` when it can (or has none). */
export type KeysProblem =
  | { readonly kind: "invalid" }
  | { readonly kind: "reserved" }
  | { readonly kind: "command"; readonly command: CommandId }
  | { readonly kind: "snippet"; readonly name: string };

export function keysProblem(
  keys: string,
  commands: ReadonlyMap<CommandId, string>,
  snippets: readonly Snippet[],
  self: string | null,
): KeysProblem | null {
  if (keys === "") return null;
  if (!isShortcut(keys)) return { kind: "invalid" };
  if (RESERVED.includes(keys)) return { kind: "reserved" };
  for (const [command, own] of commands) if (own === keys) return { kind: "command", command };
  const other = snippets.find((snippet) => snippet.id !== self && snippet.keys === keys);
  return other ? { kind: "snippet", name: other.name } : null;
}

/** The snippets each key press sends: those whose keys are a shortcut no command, pane or
 *  earlier snippet has. A command keeps its keys: a snippet never takes them. */
export function boundSnippets(snippets: readonly Snippet[], commands: ReadonlyMap<CommandId, string>): ReadonlyMap<string, Snippet> {
  const bound = new Map<string, Snippet>();
  for (const snippet of snippets) {
    const keys = snippet.keys ?? "";
    if (keys === "" || bound.has(keys)) continue;
    if (keysProblem(keys, commands, [], snippet.id) === null) bound.set(keys, snippet);
  }
  return bound;
}

/** The snippets pinned as buttons above the terminal, in the library's order. */
export function buttons(snippets: readonly Snippet[]): Snippet[] {
  return snippets.filter((snippet) => snippet.button);
}

/** Where a snippet goes from its dialog: the session in front, every member of its input
 *  group, or the sessions ticked. */
export type Destination = "session" | "group" | "chosen";

/** The sessions `destination` names, each once, in order; none when there is nothing there. */
export function sessionsFor(
  destination: Destination,
  front: number | null,
  group: readonly number[],
  chosen: readonly number[],
): number[] {
  switch (destination) {
    case "session":
      return front === null ? [] : [front];
    case "group":
      return [...group];
    case "chosen":
      return [...new Set(chosen)];
    default: {
      const unknown: never = destination;
      return unknown;
    }
  }
}

/** The form that edits a snippet: its fields as typed. */
export type SnippetForm = {
  readonly name: string;
  readonly description: string;
  readonly line: string;
  readonly keys: string;
  readonly button: boolean;
};

export const EMPTY_SNIPPET: SnippetForm = { name: "", description: "", line: "", keys: "", button: false };

export function formOf(snippet: Snippet): SnippetForm {
  return {
    name: snippet.name,
    description: snippet.description ?? "",
    line: snippet.line,
    keys: snippet.keys ?? "",
    button: snippet.button,
  };
}

/** The variables a snippet's line may use, as `${server.…}`. */
export const SNIPPET_VARIABLES = ["server.name", "server.host", "server.port", "server.user", "server.tags"] as const;

/** Why a form cannot be saved yet: the configuration checks the same, and the form says it
 *  before asking. */
export type FormProblem =
  | { readonly field: "name" }
  | { readonly field: "line"; readonly why: "empty" | "lineBreak" | "unclosed" }
  | { readonly field: "line"; readonly why: "unknown"; readonly variable: string }
  | { readonly field: "keys"; readonly problem: KeysProblem };

/** The draft to save, or the first problem of the form. */
export function draftOf(
  form: SnippetForm,
  commands: ReadonlyMap<CommandId, string>,
  snippets: readonly Snippet[],
  self: string | null,
): { readonly ok: SnippetDraft } | { readonly problem: FormProblem } {
  if (form.name.trim() === "") return { problem: { field: "name" } };
  const line = lineProblem(form.line);
  if (line !== null) return { problem: line };
  const keys = form.keys.trim();
  const taken = keysProblem(keys, commands, snippets, self);
  if (taken !== null) return { problem: { field: "keys", problem: taken } };
  return {
    ok: { name: form.name.trim(), description: form.description.trim(), line: form.line, keys, button: form.button },
  };
}

/** What is wrong with a snippet's line, as the configuration would say: empty, more than one
 *  line, or a `${…}` that is not one of its variables (`$$` writes a `$`). */
export function lineProblem(line: string): FormProblem | null {
  if (line.trim() === "") return { field: "line", why: "empty" };
  // A control character but a tab.
  if ([...line].some((c) => c !== "\t" && (c.charCodeAt(0) < 0x20 || c.charCodeAt(0) === 0x7f))) {
    return { field: "line", why: "lineBreak" };
  }
  let rest = line;
  for (;;) {
    const at = rest.indexOf("$");
    if (at < 0) return null;
    const after = rest.slice(at + 1);
    if (after.startsWith("$")) {
      rest = after.slice(1);
    } else if (after.startsWith("{")) {
      const close = after.indexOf("}");
      if (close < 0) return { field: "line", why: "unclosed" };
      const variable = after.slice(1, close);
      if (!(SNIPPET_VARIABLES as readonly string[]).includes(variable)) return { field: "line", why: "unknown", variable };
      rest = after.slice(close + 1);
    } else {
      rest = after;
    }
  }
}
