// Where the cards of the agents' calls waiting for approval are drawn (ADR-034, SSH-351). A modal
// dialog is above everything whatever its z-index, and nothing outside it can be clicked or
// focused: so the cards' element is one, always in the page, and it is moved into the dialog in
// front, and back when that closes. The cards in it stay the same ones. Moving it never gives a
// card the focus. A dialog they would cover makes room for them instead (SSH-375): it goes above
// them and scrolls. Node loads this too: tested in scripts/.

/** The element that holds the cards, while a window draws them. */
let cards: HTMLElement | null = null;
/** The dialogs open now, the one in front last. */
const dialogs: HTMLElement[] = [];
/** Tells when the cards, or a dialog that stands clear of them, change size. */
let sizes: ResizeObserver | null = null;

/** On a dialog that makes room for the cards; how much is in `--approvals-h` (styles.css). */
const MAKES_ROOM = "data-makes-room";

function place(): void {
  const where = dialogs.at(-1) ?? document.body;
  // Moved only when it must be: taking it out of the page takes the focus from a card.
  if (cards !== null && cards.parentNode !== where) where.append(cards);
  makeRoom();
}

/** Has the dialog in front make room for the cards if they would cover part of it. Once it does,
 *  it goes on until no card is left, so that it moves once and not each time its content
 *  changes. A dialog the cards do not reach stays as it is. */
function makeRoom(): void {
  const height = cards?.offsetHeight ?? 0;
  if (cards === null || height === 0) {
    for (const dialog of dialogs) {
      if (!dialog.hasAttribute(MAKES_ROOM)) continue;
      dialog.removeAttribute(MAKES_ROOM);
      // Not within the observer's own turn, which may only add what is deeper in the page.
      requestAnimationFrame(() => {
        if (dialogs.includes(dialog)) sizes?.observe(dialog);
      });
    }
    return;
  }
  const front = dialogs.at(-1);
  if (front === undefined) return;
  if (!front.hasAttribute(MAKES_ROOM)) {
    if (!overlap(front.getBoundingClientRect(), cards.getBoundingClientRect())) return;
    front.setAttribute(MAKES_ROOM, "");
    sizes?.unobserve(front);
  }
  front.style.setProperty("--approvals-h", `${height}px`);
  // What the person is typing in stays in sight in the shorter dialog.
  const focused = document.activeElement;
  if (focused !== null && front.contains(focused) && !cards.contains(focused)) focused.scrollIntoView({ block: "nearest" });
}

function overlap(a: DOMRect, b: DOMRect): boolean {
  return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

/** Draws `holder`, with the cards, in front from now on. Returns what takes it away. */
export function placeCards(holder: HTMLElement): () => void {
  cards = holder;
  sizes = new ResizeObserver(makeRoom);
  for (const each of [holder, ...dialogs]) sizes.observe(each);
  // The window's size moves both without changing theirs.
  window.addEventListener("resize", makeRoom);
  place();
  return () => {
    sizes?.disconnect();
    sizes = null;
    window.removeEventListener("resize", makeRoom);
    holder.remove();
    cards = null;
    makeRoom();
  };
}

/** `dialog` opens in front of the others: called just before it does. */
export function dialogOpens(dialog: HTMLElement): void {
  dialogs.push(dialog);
  sizes?.observe(dialog);
  place();
}

/** `dialog` closes: called while it is still in the page, so that the cards do not go with it. */
export function dialogCloses(dialog: HTMLElement): void {
  const at = dialogs.indexOf(dialog);
  if (at !== -1) dialogs.splice(at, 1);
  sizes?.unobserve(dialog);
  place();
}

/** What a dialog gives the focus back to when it closes, given what had it before: never a card.
 *  The key that closed the dialog, an Enter still held, would answer the call. */
export function focusToGiveBack(before: Element | null): Element | null {
  return before !== null && cards?.contains(before) ? null : before;
}
