import { type KeyboardEvent, useRef } from "react";
import { NO_TYPING, type TypeAhead, typeAhead, typedCharacter } from "../typeAhead";

/** Type-ahead for a file list (FILE-2): the list's key handler calls what this returns first,
 *  and stops when it answers `true` (the key was a character it took). It selects the entry
 *  with `select`, which scrolls it into view; the list's `aria-activedescendant` follows the
 *  selection, so a screen reader says the entry as it does for the arrows. What was typed
 *  starts again when the list's rows change (another folder, a new listing, another order). */
export function useTypeAhead<T>(
  rows: readonly T[],
  nameOf: (row: T) => string,
  selected: number,
  select: (index: number) => void,
): (event: KeyboardEvent<HTMLElement>) => boolean {
  const typed = useRef<TypeAhead>(NO_TYPING);
  const typedIn = useRef<readonly T[]>(rows);
  return (event) => {
    const character = typedCharacter({
      key: event.key,
      ctrlKey: event.ctrlKey,
      altKey: event.altKey,
      metaKey: event.metaKey,
      isComposing: event.nativeEvent.isComposing,
      altGraph: event.getModifierState("AltGraph"),
      target: event.target,
    });
    if (character === null) return false;
    if (typedIn.current !== rows) {
      typedIn.current = rows;
      typed.current = NO_TYPING;
    }
    const result = typeAhead(typed.current, character, event.timeStamp, rows.length, (index) => nameOf(rows[index] as T), selected);
    if (result === null) return false;
    typed.current = result.state;
    event.preventDefault();
    if (result.index !== null) select(result.index);
    return true;
  };
}
