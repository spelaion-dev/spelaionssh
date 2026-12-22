// Whether the pointer itself moved. The browser also sends mouse events when what is under a
// resting pointer changes (a list scrolled by the arrows): a list that follows the pointer would
// then take the selection or the focus back from the keyboard (SSH-355).

/** Where the pointer was, on the screen. */
export type PointerAt = { readonly screenX: number; readonly screenY: number };

/** Whether the pointer moved from `last` to `now`. With no `last` it did not, as far as is known: a
 *  menu or a list that opens under a resting pointer hears of it too. */
export function pointerMoved(last: PointerAt | null, now: PointerAt): boolean {
  return last !== null && (last.screenX !== now.screenX || last.screenY !== now.screenY);
}
