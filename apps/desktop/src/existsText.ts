// What the question about something already there says (FILE-4, ADR-010), for the explorer and for
// a drop on a terminal: what is there, where, and what would go in its place. What each answer
// does is on its button.
import type { TFunction } from "i18next";

export type ExistsText = { readonly title: string; readonly text: string };

/** A download of the server's `name` to `local`, which is there. */
export function downloadExists(t: TFunction<"shell">, name: string, local: string): ExistsText {
  return { title: t("shell:files.existsTitle", { name }), text: t("shell:files.existsBody", { name, local }) };
}

/** An upload of `places` into the server's `folder`, asked once for all of them; `null` when none
 *  is there. */
export function uploadExists(
  t: TFunction<"shell">,
  places: readonly { readonly remote: string; readonly exists: boolean }[],
  folder: string,
): ExistsText | null {
  const there = places.filter((place) => place.exists);
  const [first] = there;
  if (first === undefined) return null;
  if (places.length > 1) {
    return { title: t("shell:files.existsTitleMany"), text: t("shell:files.existsBodyUploadMany", { count: String(there.length), folder }) };
  }
  const { remote } = first;
  const name = remote.split("/").pop() ?? remote;
  return { title: t("shell:files.existsTitle", { name }), text: t("shell:files.existsBodyUpload", { remote, name }) };
}
