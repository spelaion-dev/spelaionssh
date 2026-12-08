// How a session shows its server's environment type (SSH-131, CONN-3): its name, always as
// text, in the tab and the pane's header; with the settings, a border of its tone around the
// pane and a tint of it on the terminal's background. The tones are the interface's tokens
// (`--tone-*`, `--terminal-*` in `styles.css`): this only mixes what they say.
import type { TFunction } from "i18next";
import type { BuiltInTypeItem, EnvironmentNameItem, ToneItem } from "./bindings";

/** A tab's environment type, as it shows: its name, and the tone of its badge. Only a color: a
 *  guarded type looks like any other of its tone; what makes it guarded is that it asks. */
export type Environment = { readonly name: EnvironmentNameItem; readonly tone: ToneItem };

/** An environment type's name as the interface shows it (ADR-027): a built-in type's from the
 *  texts, in the interface's language; one a file writes as written, in every language. The core
 *  says which it is: this never reads a server's `env` nor compares names. */
export function environmentName(t: TFunction<"shell">, name: EnvironmentNameItem): string {
  switch (name.kind) {
    case "builtIn":
      return builtInName(t, name.id);
    case "written":
      return name.text;
    default: {
      const unknown: never = name;
      return unknown;
    }
  }
}

function builtInName(t: TFunction<"shell">, id: BuiltInTypeItem): string {
  switch (id) {
    case "dev":
      return t("shell:environmentTypes.dev");
    case "test":
      return t("shell:environmentTypes.test");
    case "prod":
      return t("shell:environmentTypes.prod");
    default: {
      const unknown: never = id;
      return unknown;
    }
  }
}

/** The classes of an environment type's badge: soft in its tone, and solid for Production alone
 *  (SpelaionDB's ADR-029), the built-in type the core names `prod`; never by its written name. */
export function badgeClass(environment: Pick<Environment, "name" | "tone">): string {
  const solid = environment.name.kind === "builtIn" && environment.name.id === "prod";
  return solid ? `badge badge-solid tone-${environment.tone}` : `badge tone-${environment.tone}`;
}

/** How much of the tone a tinted terminal's background takes. */
export const TINT_SHARE = 0.12;

/** The contrast a tinted terminal keeps between its text and its background, at least: WCAG's
 *  AAA level for normal text. */
export const TINT_MIN_CONTRAST = 7;

type Rgb = readonly [number, number, number];

/** A `#rrggbb` color's channels; `null` for any other form. */
function rgbOf(color: string): Rgb | null {
  const match = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color.trim());
  if (!match) return null;
  return [Number.parseInt(match[1] ?? "0", 16), Number.parseInt(match[2] ?? "0", 16), Number.parseInt(match[3] ?? "0", 16)];
}

function hexOf([r, g, b]: Rgb): string {
  return `#${[r, g, b].map((channel) => Math.round(channel).toString(16).padStart(2, "0")).join("")}`;
}

/** `background` with `share` of `tone` mixed in, as `#rrggbb`; `background` as it is when either
 *  is not a `#rrggbb` color. */
export function tinted(background: string, tone: string, share = TINT_SHARE): string {
  const base = rgbOf(background);
  const over = rgbOf(tone);
  if (!base || !over) return background;
  return hexOf([0, 1, 2].map((i) => (base[i] ?? 0) * (1 - share) + (over[i] ?? 0) * share) as unknown as Rgb);
}

/** WCAG's contrast ratio between two `#rrggbb` colors, from 1 to 21; `null` for another form. */
export function contrast(a: string, b: string): number | null {
  const one = rgbOf(a);
  const other = rgbOf(b);
  if (!one || !other) return null;
  const luminance = (rgb: Rgb) => {
    const [r, g, b] = rgb.map((channel) => {
      const c = channel / 255;
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    }) as unknown as Rgb;
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const [light, dark] = [luminance(one), luminance(other)].sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}
