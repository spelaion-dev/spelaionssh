// The theme follows the system's: `data-theme` on <html> selects the token block of
// `styles.css`, and changes when the system's theme does. A setting to choose it comes later.

export type Theme = "light" | "dark";

const darkScheme = window.matchMedia("(prefers-color-scheme: dark)");

function apply(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
}

/** Applies the system's theme now and whenever it changes. */
export function followSystemTheme(): void {
  apply(darkScheme.matches ? "dark" : "light");
  darkScheme.addEventListener("change", (event) => apply(event.matches ? "dark" : "light"));
}
