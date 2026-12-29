// Every text that counts something reads well with 0, 1 and 2, in both languages (SSH-363).
import assert from "node:assert/strict";
import { test } from "node:test";
import { COUNTED, countedKey } from "../src/counted.ts";
import { translator } from "./texts.mjs";

/** The texts whose number goes after a colon, and the values that count something in each. */
const AFTER_A_COLON = {
  "views.agentsProposals": ["count"],
  "settings.keysLocked": ["keys", "passwords"],
  "import.found": ["servers", "profiles"],
  "import.written": ["count"],
  "import.reason.otherSettings": ["count"],
  "files.count": ["count"],
  "files.countWithoutSftp": ["count"],
  "files.countInContainer": ["count"],
  "files.existsBodyUploadMany": ["count"],
  "files.editState.uploaded": ["count"],
  "compare.bySize": ["files"],
  "transfers.state.syncDone": ["files", "deleted"],
  "transfers.state.syncDoneInPart": ["files", "deleted", "skipped", "times"],
  "snippets.exported": ["count"],
  "clusters.state.missingValues": ["count"],
  "proposals.flag.loginCommands": ["count"],
  "proposals.flag.loginCommandsFrom": ["count"],
  "groups.mark": ["count"],
  "groups.markNotConnected": ["count", "notConnected"],
  "groups.join": ["count"],
};
/** What else those texts name. */
const NAMES = { name: "web", file: "sessions.txt", folder: "putty", connection: "7", container: "app", from: "eu", group: "3", bytes: "4 KB", host: "web", type: "Production" };
const LANGUAGES = ["en", "es"];

test("a number after a colon has no word agreeing with it, with 0, 1 and 2", () => {
  for (const lang of LANGUAGES) {
    for (const [key, counts] of Object.entries(AFTER_A_COLON)) {
      for (const count of ["0", "1", "2"]) {
        const marked = Object.fromEntries(counts.map((name) => [name, `<${count}>`]));
        const says = translator(lang)(key, { ...NAMES, ...marked });
        // After its colon, and then the end, a mark or a line of its own: never a noun.
        const alone = says.match(/: <\d>(?=$|[.,)]| ·)/g) ?? [];
        assert.equal(alone.length, counts.length, `${lang} ${key}: ${says}`);
        assert.equal(says.match(/<\d>/g).length, counts.length, `${lang} ${key}: ${says}`);
      }
    }
  }
});

test("a pair of keys has its own words for one, and the number in every other", () => {
  const says = (lang, text, count) => translator(lang)(countedKey(text, count), { ...NAMES, count: String(count) });
  const expected = {
    "pasteQuestion.more": { en: ["And 0 more lines.", "And 1 more line.", "And 2 more lines."], es: ["Y 0 líneas más.", "Y 1 línea más.", "Y 2 líneas más."] },
    "import.confirm": { en: ["Import 0 servers", "Import 1 server", "Import 2 servers"], es: ["Importar 0 servidores", "Importar 1 servidor", "Importar 2 servidores"] },
    "forwards.started": {
      en: ["0 forwards of web are starting: Forwards shows them.", "1 forward of web is starting: Forwards shows it.", "2 forwards of web are starting: Forwards shows them."],
      es: ["Se están iniciando 0 reenvíos de web: los verás en Reenvíos.", "Se está iniciando 1 reenvío de web: lo verás en Reenvíos.", "Se están iniciando 2 reenvíos de web: los verás en Reenvíos."],
    },
    "pods.ask.title": {
      en: ["Open 0 pods of web in one input group?", "Open 1 pod of web?", "Open 2 pods of web in one input group?"],
      es: ["¿Abrir 0 pods de web en un grupo de entrada?", "¿Abrir 1 pod de web?", "¿Abrir 2 pods de web en un grupo de entrada?"],
    },
    "pods.ask.body": {
      en: ["Each opens in a pane of one tab, and what is typed in one goes to all 0.", "It opens in a tab of its own.", "Each opens in a pane of one tab, and what is typed in one goes to all 2."],
      es: ["Cada uno se abre en un panel de una pestaña, y lo que se escribe en uno llega a los 0.", "Se abre en una pestaña propia.", "Cada uno se abre en un panel de una pestaña, y lo que se escribe en uno llega a los 2."],
    },
    "pods.ask.guarded": {
      en: ["web is a Production server: every line reaches all of them at once.", "web is a Production server: every line reaches the pod at once.", "web is a Production server: every line reaches all of them at once."],
      es: ["web es un servidor de Production: cada línea llega a todos a la vez.", "web es un servidor de Production: cada línea llega al pod al momento.", "web es un servidor de Production: cada línea llega a todos a la vez."],
    },
    "updates.work.session": {
      en: ["0 live sessions", "1 live session", "2 live sessions"],
      es: ["0 sesiones activas", "1 sesión activa", "2 sesiones activas"],
    },
    "updates.work.transfer": {
      en: ["0 unfinished transfers", "1 unfinished transfer", "2 unfinished transfers"],
      es: ["0 transferencias sin terminar", "1 transferencia sin terminar", "2 transferencias sin terminar"],
    },
    "updates.work.forward": {
      en: ["0 forwards", "1 forward", "2 forwards"],
      es: ["0 reenvíos", "1 reenvío", "2 reenvíos"],
    },
    "updates.work.run": {
      en: ["0 commands running on servers", "1 command running on servers", "2 commands running on servers"],
      es: ["0 comandos ejecutándose en servidores", "1 comando ejecutándose en servidores", "2 comandos ejecutándose en servidores"],
    },
    "updates.work.edit": {
      en: ["0 files open for editing", "1 file open for editing", "2 files open for editing"],
      es: ["0 archivos en edición", "1 archivo en edición", "2 archivos en edición"],
    },
    "updates.work.publicKey": {
      en: ["0 keys being installed on servers", "1 key being installed on a server", "2 keys being installed on servers"],
      es: ["0 claves instalándose en servidores", "1 clave instalándose en un servidor", "2 claves instalándose en servidores"],
    },
    "updates.work.startupFile": {
      en: ["0 startup files being changed on servers", "1 startup file being changed on a server", "2 startup files being changed on servers"],
      es: ["0 archivos de arranque modificándose en servidores", "1 archivo de arranque modificándose en un servidor", "2 archivos de arranque modificándose en servidores"],
    },
    "updates.work.container": {
      en: ["0 containers starting or stopping", "1 container starting or stopping", "2 containers starting or stopping"],
      es: ["0 contenedores arrancando o parando", "1 contenedor arrancando o parando", "2 contenedores arrancando o parando"],
    },
    "updates.work.deletion": {
      en: ["0 folders being deleted", "1 folder being deleted", "2 folders being deleted"],
      es: ["0 carpetas eliminándose", "1 carpeta eliminándose", "2 carpetas eliminándose"],
    },
    "updates.work.xServer": {
      en: ["0 X servers started by the app", "1 X server started by the app", "2 X servers started by the app"],
      es: ["0 servidores X iniciados por la aplicación", "1 servidor X iniciado por la aplicación", "2 servidores X iniciados por la aplicación"],
    },
    "pods.ask.confirm": { en: ["Open 0 pods", "Open 1 pod", "Open 2 pods"], es: ["Abrir 0 pods", "Abrir 1 pod", "Abrir 2 pods"] },
  };
  assert.deepEqual(Object.keys(expected).sort(), [...COUNTED].sort());
  for (const lang of LANGUAGES) {
    for (const text of COUNTED) assert.deepEqual([0, 1, 2].map((count) => says(lang, text, count)), expected[text][lang], `${lang} ${text}`);
  }
});

test("the forwards' button reads the same with any number", () => {
  assert.equal(translator("en")("views.forwardsRunning", { count: "1" }), "Forwards (1 running)");
  assert.equal(translator("es")("views.forwardsRunning", { count: "1" }), "Reenvíos (1 en marcha)");
});
