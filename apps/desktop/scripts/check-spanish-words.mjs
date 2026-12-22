// Fails the build when a Spanish text calls a thing by a word the interface does not use for it
// (SSH-364): each thing has one word, listed in `docs/ui-guidelines.md`, "Words in Spanish".
// "Orden" (a sequence) and "carpeta personal" (the app's own folder) are right words in their own
// sense, so only the phrases that give them the other sense are refused.
import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { flatten } from "./check-i18n.mjs";

/** `source`, as a pattern that starts at the start of a word: `\b` does not know accents. */
const word = (source) => new RegExp(`(?<!\\p{L})(?:${source})`, "iu");
const END = "(?!\\p{L})";

/** Each wrong word or phrase, and the one to write. */
const WORDS = [
  { wrong: word("ficheros?"), right: "archivo" },
  { wrong: word("frases? de contraseña"), right: "frase de paso" },
  { wrong: word("redirec|redirig|redirij"), right: "reenvío, reenviar" },
  { wrong: word(`(?:la|una|cada|esta|esa|otra|ninguna|primera) orden${END}|órdenes|orden (?:externa|de 1Password)`), right: "comando" },
  { wrong: /<orden>/iu, right: "comando" },
  { wrong: word(`(?:el|del|al|un|este|ese|otro|ningún|próximo|nuevo|mismo|los|unos) shells?${END}|shells? (?:nuevo|abierto|remoto)s?${END}`), right: "shell, feminine: la shell" },
  { wrong: word("int[ée]rpretes?"), right: "shell" },
  { wrong: word(`(?:la|una|esta|esa|otra|ninguna|próxima|nueva|misma|las|unas) terminal(?:es)?${END}`), right: "terminal, masculine: el terminal" },
  { wrong: word("ordenador"), right: "equipo" },
  { wrong: word("b[oó]rr(?!ador|os)"), right: "eliminar" },
  { wrong: word("post-?cu[aá]ntic"), right: "poscuántica" },
  { wrong: word("mosaico"), right: "cuadrícula" },
  { wrong: word(`carpetas? de inicio|directorios? personal|~/? es (?:la|tu) carpeta personal|carpeta personal (?:del servidor|de la cuenta)`), right: "carpeta de usuario" },
];

/** The wrong words of a table of texts: `[{ key, word, right }]`. */
export function wrongWords(table) {
  return Object.entries(flatten(table)).flatMap(([key, text]) =>
    WORDS.flatMap(({ wrong, right }) => {
      const found = wrong.exec(text);
      return found ? [{ key, word: found[0], right }] : [];
    }),
  );
}

function main() {
  const dir = resolve(import.meta.dirname, "../src/locales/es");
  const found = readdirSync(dir)
    .filter((name) => name.endsWith(".json"))
    .flatMap((name) => wrongWords(JSON.parse(readFileSync(join(dir, name), "utf8"))).map((one) => ({ name, ...one })));
  if (found.length > 0) {
    console.error(
      `A Spanish text uses another word for a thing that has one (docs/ui-guidelines.md, "Words in Spanish"):\n${found
        .map((f) => `es/${f.name}: ${f.key}: "${f.word}" (write: ${f.right})`)
        .join("\n")}`,
    );
    process.exitCode = 1;
  } else {
    console.log("Spanish words: each thing has one.");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
