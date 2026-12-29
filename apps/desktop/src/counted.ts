// Texts with a number that need other words for one (PLAT-3): a pair of keys, `…One` and
// `…Many`. A text whose number goes after a colon ("Entries: 1") reads well with any and needs
// no pair (docs/ui-guidelines.md, "Layout, keyboard and language").

/** The texts that are a pair, by what their two keys start with. */
export const COUNTED = [
  "pasteQuestion.more",
  "import.confirm",
  "forwards.started",
  "pods.ask.title",
  "pods.ask.body",
  "pods.ask.guarded",
  "pods.ask.confirm",
  "updates.work.session",
  "updates.work.transfer",
  "updates.work.forward",
  "updates.work.run",
  "updates.work.edit",
  "updates.work.publicKey",
  "updates.work.startupFile",
  "updates.work.container",
  "updates.work.deletion",
  "updates.work.xServer",
] as const;

/** The key of `text` that says `count`: `…One` for one, `…Many` for any other, none included. */
export function countedKey(text: (typeof COUNTED)[number], count: number): string {
  return `${text}${count === 1 ? "One" : "Many"}`;
}
