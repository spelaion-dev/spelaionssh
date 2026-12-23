// The focus on a text field of a page that scrolls. WebKitGTK brings into view only the text in it:
// the field's own edge, and the focus ring around it, stay cut by the page's (SSH-369). WebView2
// brings the whole field, as both do with every other control.
import type { FocusEvent } from "react";

/** Brings the whole of a text field that takes the focus into view, with the room the page keeps
 *  at its edges (`scroll-padding`). One in view does not move, nor one being clicked: nothing
 *  slides under the pointer. */
export function showWholeField({ target }: FocusEvent): void {
  if (!(target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) || target.matches(":active")) return;
  target.scrollIntoView({ block: "nearest", inline: "nearest" });
}
