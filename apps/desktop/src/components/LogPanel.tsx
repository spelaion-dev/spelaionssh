import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { Icon } from "./Icons";

/** A session's connection log (TERM-12, SSH-156): what each hop of its route did, what the
 *  core did with the connection and why the session stopped, as the core keeps it. Saved to a
 *  file only when the person asks; the file holds exactly these lines. `lines` is what the
 *  window has heard; the core's own list replaces it when the panel opens. */
export function LogPanel({
  session,
  lines,
  onLines,
  onClose,
}: {
  session: number;
  lines: readonly string[];
  onLines: (lines: readonly string[]) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const [saved, setSaved] = useState<{ readonly kind: "saved"; readonly path: string } | { readonly kind: "failed"; readonly message: string } | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const onLinesRef = useRef(onLines);
  onLinesRef.current = onLines;

  useEffect(() => {
    void commands.sessionLog(session).then((result) => {
      if (result.status === "ok") onLinesRef.current(result.data);
    });
  }, [session]);

  // The newest line in view, as it arrives.
  const count = lines.length;
  useEffect(() => {
    if (count > 0) list.current?.lastElementChild?.scrollIntoView({ block: "nearest" });
  }, [count]);

  const save = async () => {
    const result = await commands.saveSessionLog(session);
    setSaved(result.status === "ok" ? { kind: "saved", path: result.data } : { kind: "failed", message: errorText(t, "saveLog", result.error) });
  };

  return (
    <section className="log-panel" aria-label={t("log.title")}>
      <div className="log-header">
        <h3 className="log-title">{t("log.title")}</h3>
        <button type="button" className="button" onClick={() => void save()} disabled={lines.length === 0}>
          {t("log.save")}
        </button>
        <button type="button" className="icon-button" aria-label={t("log.close")} title={t("log.close")} onClick={onClose}>
          <Icon name="close" />
        </button>
      </div>
      <p className="log-help">{t("log.help")}</p>
      {lines.length === 0 ? (
        <p className="log-help">{t("log.empty")}</p>
      ) : (
        <ol ref={list} className="log-lines">
          {lines.map((line, index) => (
            // Lines are only ever added: their place is their identity.
            <li key={index}>{line}</li>
          ))}
        </ol>
      )}
      {saved?.kind === "saved" && (
        <p className="log-help" role="status">
          {t("log.saved", { path: saved.path })}
        </p>
      )}
      {saved?.kind === "failed" && (
        <p className="field-error" role="alert">
          <Icon name="error" />
          {saved.message}
        </p>
      )}
    </section>
  );
}
