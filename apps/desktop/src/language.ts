// Which of the app's languages the interface uses: the first of the system's that it has, or
// English (PLAT-3). Kept apart from `i18n.ts` so it can be tested without a page.

export const LANGUAGES = ["en", "es"] as const;
export type Language = (typeof LANGUAGES)[number];

/** The first of `languages` (BCP 47 tags, the system's order) that the app has, or English. */
export function systemLanguage(languages: readonly string[]): Language {
  for (const tag of languages) {
    const primary = tag.toLowerCase().split("-")[0];
    const found = LANGUAGES.find((language) => language === primary);
    if (found) return found;
  }
  return "en";
}
