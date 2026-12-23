import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ImportPreviewItem_Serialize, ImportSourceItem, ImportWrittenItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { errorDetail } from "../connections";
import { countedKey } from "../counted";
import { sayText } from "../sessionState";
import { noteText, previewSummary, serverText, sourceKey, type Text, writtenTexts } from "../importFrom";
import { idProblemSaid } from "../reasons";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

type Step =
  | { readonly kind: "choose" }
  | { readonly kind: "reading" }
  | { readonly kind: "preview"; readonly preview: ImportPreviewItem_Serialize }
  | { readonly kind: "writing"; readonly preview: ImportPreviewItem_Serialize }
  | { readonly kind: "written"; readonly done: ImportWrittenItem_Serialize };

/** "Import from OpenSSH…", "…PuTTY…" and "…WinSSHTerm…" (CONN-7, SSH-167, SSH-70): another
 *  program's connections (an OpenSSH client configuration, a registry export or folder of
 *  PuTTY's sessions, WinSSHTerm's `connections.xml`), read by the configuration; before
 *  anything is written, the servers and network profiles they give and the report of
 *  everything not imported; "Import" writes them under the personal folder's folders of that
 *  program and says which files were kept because they were already there. */
export function ImportFrom({ source, onCancel, onImported }: { source: ImportSourceItem; onCancel: () => void; onImported: () => void }) {
  const { t } = useTranslation("shell");
  const tr = (part: Text) => t(part.key, { ...part.values });
  const id = useId();
  const [path, setPath] = useState("");
  const [step, setStep] = useState<Step>({ kind: "choose" });
  const [failure, setFailure] = useState<string | null>(null);
  const detail = (error: Parameters<typeof errorDetail>[0]) => {
    return sayText(t, errorDetail(error));
  };
  const read = async (event: FormEvent) => {
    event.preventDefault();
    setFailure(null);
    setStep({ kind: "reading" });
    const result = await commands.importPreview(source, path);
    if (result.status === "ok") setStep({ kind: "preview", preview: result.data });
    else {
      setFailure(t("import.couldNotRead", { detail: detail(result.error) }));
      setStep({ kind: "choose" });
    }
  };
  const write = async (preview: ImportPreviewItem_Serialize) => {
    setStep({ kind: "writing", preview });
    const result = await commands.importWrite(source, path);
    if (result.status === "ok") {
      setStep({ kind: "written", done: result.data });
      onImported();
    } else {
      setFailure(t("import.couldNotWrite", { detail: detail(result.error) }));
      setStep({ kind: "preview", preview });
    }
  };
  const preview = step.kind === "preview" || step.kind === "writing" ? step.preview : null;
  return (
    <Dialog title={t(sourceKey(source, "title"))} size="lg" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void read(event)}>
        <div className="field">
          <label htmlFor={`${id}-file`}>{t(sourceKey(source, "file"))}</label>
          <div className="field-row">
            <input
              id={`${id}-file`}
              className="input input-code field-grow"
              data-autofocus
              spellCheck={false}
              placeholder={t(sourceKey(source, "filePlaceholder"))}
              value={path}
              onChange={(event) => {
                setPath(event.target.value);
                if (step.kind !== "choose") setStep({ kind: "choose" });
              }}
            />
            <button type="submit" className="button" disabled={step.kind === "reading" || step.kind === "writing"}>
              {t("import.read")}
            </button>
          </div>
          <p className="field-help">{t(sourceKey(source, "fileHelp"))}</p>
        </div>
      </form>
      {step.kind === "reading" && <p className="dialog-text">{t("import.reading")}</p>}
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      {preview && (
        <div className="import-preview">
          <p className="dialog-text">{tr(previewSummary(preview))}</p>
          {preview.servers.length > 0 && (
            <section aria-labelledby={`${id}-servers`}>
              <h3 id={`${id}-servers`} className="field-label">
                {t("import.servers")}
              </h3>
              <ul className="import-list input-code">
                {preview.servers.map((server) => (
                  <li key={server.id}>{tr(serverText(server))}</li>
                ))}
              </ul>
            </section>
          )}
          {preview.profiles.length > 0 && (
            <section aria-labelledby={`${id}-profiles`}>
              <h3 id={`${id}-profiles`} className="field-label">
                {t("import.profiles")}
              </h3>
              <ul className="import-list input-code">
                {preview.profiles.map((profile) => (
                  <li key={profile.name}>{t("import.profileHops", { name: profile.name, hops: profile.hops.join(" → ") })}</li>
                ))}
              </ul>
            </section>
          )}
          <section aria-labelledby={`${id}-report`}>
            <h3 id={`${id}-report`} className="field-label">
              {t("import.report")}
            </h3>
            {preview.notes.length === 0 ? (
              <p className="field-help">{t("import.reportNone")}</p>
            ) : (
              <ul className="import-list import-report">
                {preview.notes.map((note, index) => (
                  <li key={`${note.line ?? "-"}-${index}`}>{sayText(t, noteText(note, idProblemSaid))}</li>
                ))}
              </ul>
            )}
          </section>
        </div>
      )}
      {step.kind === "written" && (
        <ul className="import-list" role="status">
          {writtenTexts(step.done, errorDetail).map((part, index) => (
            <li key={`${part.key}-${index}`}>{sayText(t, part)}</li>
          ))}
        </ul>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" onClick={onCancel}>
          {step.kind === "written" ? t("import.close") : t("dialog.cancel")}
        </button>
        {preview && preview.servers.length > 0 && (
          <button type="button" className="button button-primary" disabled={step.kind === "writing"} onClick={() => void write(preview)}>
            {t(countedKey("import.confirm", preview.servers.length), { count: String(preview.servers.length) })}
          </button>
        )}
      </div>
    </Dialog>
  );
}
