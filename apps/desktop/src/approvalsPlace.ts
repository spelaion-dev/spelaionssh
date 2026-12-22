// Where the cards of the agents' calls waiting for approval are drawn (ADR-034, SSH-351). A modal
// dialog is above everything whatever its z-index, and nothing outside it can be clicked or
// focused: so the cards' element is one, always in the page, and it is moved into the dialog in
// front, and back when that closes. The cards in it stay the same ones. Moving it never gives a
// card the focus. Node loads this too: tested in scripts/.

/** The element that holds the cards, while a window draws them. */
let cards: HTMLElement | null = null;
/** The dialogs open now, the one in front last. */
const dialogs: HTMLElement[] = [];

function place(): void {
  const where = dialogs.at(-1) ?? document.body;
  // Moved only when it must be: taking it out of the page takes the focus from a card.
  if (cards !== null && cards.parentNode !== where) where.append(cards);
}

/** Draws `holder`, with the cards, in front from now on. Returns what takes it away. */
export function placeCards(holder: HTMLElement): () => void {
  cards = holder;
  place();
  return () => {
    holder.remove();
    cards = null;
  };
}

/** `dialog` opens in front of the others: called just before it does. */
export function dialogOpens(dialog: HTMLElement): void {
  dialogs.push(dialog);
  place();
}

/** `dialog` closes: called while it is still in the page, so that the cards do not go with it. */
export function dialogCloses(dialog: HTMLElement): void {
  const at = dialogs.indexOf(dialog);
  if (at !== -1) dialogs.splice(at, 1);
  place();
}

/** What a dialog gives the focus back to when it closes, given what had it before: never a card.
 *  The key that closed the dialog, an Enter still held, would answer the call. */
export function focusToGiveBack(before: Element | null): Element | null {
  return before !== null && cards?.contains(before) ? null : before;
}
