// Type-ahead in a file list (FILE-2), as in WinSCP or the system's file manager: letters typed
// while the list has the focus go to the first entry whose name starts with them. The logic
// that needs no window; `components/typeAhead.ts` is the hook the lists use.

/** How long after a character the next one still adds to the prefix, in milliseconds. */
export const TYPE_AHEAD_PAUSE_MS = 1000;

/** What has been typed: the prefix, lowercased, and when its last character came. */
export type TypeAhead = { readonly prefix: string; readonly at: number };

/** Nothing typed yet. */
export const NO_TYPING: TypeAhead = { prefix: "", at: Number.NEGATIVE_INFINITY };

/** What a key event says, as far as type-ahead needs it. */
export type TypedKey = {
  readonly key: string;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly metaKey: boolean;
  /** An input method is still composing the character. */
  readonly isComposing: boolean;
  /** AltGr is held: on Windows it also sets `ctrlKey` and `altKey`, and makes a character. */
  readonly altGraph: boolean;
  /** Where the key was pressed. */
  readonly target: unknown;
};

/** Whether `target` is a field that takes text (an input, a text area, a select, something
 *  editable): type-ahead never takes its keys. A terminal's input is a text area. */
export function inTextField(target: unknown): boolean {
  if (typeof target !== "object" || target === null) return false;
  const element = target as { readonly tagName?: unknown; readonly isContentEditable?: unknown };
  if (element.isContentEditable === true) return true;
  const tag = typeof element.tagName === "string" ? element.tagName.toUpperCase() : "";
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}

/** The character a key types, or `null` when it is no character for type-ahead: a named key
 *  (Enter, F2, an arrow), a shortcut (Ctrl, Cmd or Alt held, unless it is AltGr making a
 *  character), a key of an input method still composing, or one pressed in a text field. */
export function typedCharacter(event: TypedKey): string | null {
  if (event.isComposing || inTextField(event.target)) return null;
  if (event.metaKey || (!event.altGraph && (event.ctrlKey || event.altKey))) return null;
  // A named key is a word ("Enter", "Dead"); a character is one code point.
  return Array.from(event.key).length === 1 ? event.key : null;
}

/** Where type-ahead goes in a list of `count` entries whose names `nameAt` gives, in the
 *  list's order, the selection at `current`, for `character` typed at `now` (milliseconds):
 *
 *  - a character typed within `TYPE_AHEAD_PAUSE_MS` of the one before adds to the prefix,
 *    which goes to the selected entry if it starts with it, else to the first that does;
 *  - after a pause it starts a new prefix, which goes to the first entry starting with it;
 *  - the same letter again, after a pause or quickly when no name starts with it repeated,
 *    goes to the next entry starting with it after the selected one, around the end;
 *  - no entry matches: the index is `null`, and the selection stays.
 *
 *  Names are compared without case. A space that would start a prefix is not taken (the
 *  result is `null`), so it keeps doing what it did. */
export function typeAhead(
  state: TypeAhead,
  character: string,
  now: number,
  count: number,
  nameAt: (index: number) => string,
  current: number,
): { readonly state: TypeAhead; readonly index: number | null } | null {
  const fresh = !(now - state.at <= TYPE_AHEAD_PAUSE_MS);
  const before = fresh ? "" : state.prefix;
  if (before === "" && character === " ") return null;
  const letter = character.toLowerCase();
  const prefix = before + letter;
  const next: TypeAhead = { prefix, at: now };
  const starts = (index: number, start: string) => nameAt(index).toLowerCase().startsWith(start);
  const first = (start: string): number | null => {
    for (let index = 0; index < count; index++) if (starts(index, start)) return index;
    return null;
  };
  const selected = current >= 0 && current < count ? current : null;

  if (prefix !== letter) {
    if (selected !== null && starts(selected, prefix)) return { state: next, index: selected };
    const found = first(prefix);
    if (found !== null) return { state: next, index: found };
  }
  // The same letter again: the prefix before, stale or not, is only that letter.
  const again = state.prefix !== "" && Array.from(state.prefix).every((one) => one === letter);
  if (prefix !== letter && !again) return { state: next, index: null };
  if (again && selected !== null && starts(selected, letter)) {
    for (let step = 1; step <= count; step++) {
      const index = (selected + step) % count;
      if (starts(index, letter)) return { state: next, index };
    }
  }
  return { state: next, index: first(letter) };
}
