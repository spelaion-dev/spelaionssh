// The interface's texts (PLAT-3): every one has a key in English and in Spanish, under
// `locales/`, and `scripts/check-i18n.mjs` fails the build when one is missing in either. The
// language follows the system's; English when the system asks for neither.
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import enShell from "./locales/en/shell.json";
import esShell from "./locales/es/shell.json";
import { LANGUAGES, systemLanguage } from "./language";

const language = systemLanguage(navigator.languages?.length ? navigator.languages : [navigator.language]);

void i18n.use(initReactI18next).init({
  resources: {
    en: { shell: enShell },
    es: { shell: esShell },
  },
  lng: language,
  fallbackLng: "en",
  supportedLngs: [...LANGUAGES],
  ns: ["shell"],
  defaultNS: "shell",
  initAsync: false,
  interpolation: { escapeValue: false }, // React escapes interpolated text when rendering.
});
document.documentElement.lang = language;

export default i18n;
