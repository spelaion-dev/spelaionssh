import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type ExportSummaryItem,
  type ImportedItemView,
  type ItemRef,
  type PreviewItemView,
} from "../bindings";
import { errorText } from "../errorText";
import { clearedHere } from "../left";
import { sayText } from "../sessionState";
import { itemKey, itemLabelKey, outcomeText, previewText } from "../transfer";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** Settings → Connections → "Move to another machine" (SSH-74, ADR-023): the export and the
 *  import of personal servers, as two buttons and their dialogs. */
export function MoveConnections() {
  const { t } = useTranslation("shell");
  const [open, setOpen] = useState<"none" | "export" | "import">("none");
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{t("transfer.title")}</label>
      <p className="field-help">{t("transfer.help")}</p>
      <div className="values-row">
        <button id={id} type="button" className="button" onClick={() => setOpen("export")}>
          {t("transfer.export")}
        </button>
        <button type="button" className="button" onClick={() => setOpen("import")}>
          {t("transfer.import")}
        </button>
      </div>
      {open === "export" && <ExportDialog onClose={() => setOpen("none")} />}
      {open === "import" && <ImportDialog onClose={() => setOpen("none")} />}
    </div>
  );
}

/** Reads a secret field and empties it: a passphrase never enters React state. */
function take(field: HTMLInputElement | null): string {
  const value = field?.value ?? "";
  if (field) field.value = "";
  return value;
}

function ExportDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation("shell");
  const [path, setPath] = useState("");
  const [failure, setFailure] = useState<string | null>(null);
  const [done, setDone] = useState<ExportSummaryItem | null>(null);
  const [busy, setBusy] = useState(false);
  const passphrase = useRef<HTMLInputElement>(null);
  const confirm = useRef<HTMLInputElement>(null);
  const id = useId();
  const run = async () => {
    setBusy(true);
    setFailure(null);
    const result = await commands.exportConnections(path, take(passphrase.current), take(confirm.current));
    setBusy(false);
    if (result.status === "ok") setDone(result.data);
    else setFailure(errorText(t, "export", result.error));
  };
  return (
    <Dialog title={t("transfer.exportTitle")} size="md" onCancel={onClose}>
      {done ? (
        <>
          <p className="dialog-text" role="status">
            {t("transfer.exported", { servers: done.servers, folders: done.folders, profiles: done.profiles, secrets: done.secrets })}
          </p>
          {done.withoutKeychain && <p className="dialog-warning">{t("transfer.noKeychain")}</p>}
          <p className="dialog-text">{t("transfer.deleteAfter")}</p>
          <div className="dialog-actions">
            <button type="button" className="button button-primary" data-autofocus onClick={onClose}>
              {t("dialog.close")}
            </button>
          </div>
        </>
      ) : (
        <form
          className="form"
          onSubmit={(event) => {
            event.preventDefault();
            void run();
          }}
        >
          <p className="dialog-warning">{t("transfer.exportWarning")}</p>
          <div className="field">
            <label htmlFor={`${id}-path`}>{t("transfer.file")}</label>
            <input
              id={`${id}-path`}
              className="input input-code"
              data-autofocus
              spellCheck={false}
              autoComplete="off"
              value={path}
              onChange={(event) => setPath(event.target.value)}
            />
            <p className="field-help">{t("transfer.fileHelp")}</p>
          </div>
          <div className="field">
            <label htmlFor={`${id}-pass`}>{t("transfer.passphrase")}</label>
            <input id={`${id}-pass`} ref={passphrase} className="input" type="password" autoComplete="new-password" />
            <p className="field-help">{t("transfer.passphraseHelp")}</p>
          </div>
          <div className="field">
            <label htmlFor={`${id}-confirm`}>{t("transfer.confirm")}</label>
            <input id={`${id}-confirm`} ref={confirm} className="input" type="password" autoComplete="new-password" />
          </div>
          {failure !== null && (
            <p className="dialog-error" role="alert">
              <Icon name="error" />
              <span>{failure}</span>
            </p>
          )}
          <div className="dialog-actions">
            <button type="button" className="button" onClick={onClose}>
              {t("dialog.cancel")}
            </button>
            <button type="submit" className="button button-primary" disabled={busy || path.trim() === ""}>
              {t("transfer.exportAction")}
            </button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

type ImportStep =
  | { readonly kind: "choose" }
  | { readonly kind: "preview"; readonly items: readonly PreviewItemView[] }
  | { readonly kind: "done"; readonly report: readonly ImportedItemView[] };

function ImportDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation("shell");
  const [path, setPath] = useState("");
  const [step, setStep] = useState<ImportStep>({ kind: "choose" });
  const [replace, setReplace] = useState<ReadonlySet<string>>(new Set());
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // The passphrase stays in its field until the import is done, then the field is emptied.
  const passphrase = useRef<HTMLInputElement>(null);
  const id = useId();
  const read = async () => {
    setBusy(true);
    setFailure(null);
    const result = await commands.previewImport(path, passphrase.current?.value ?? "");
    setBusy(false);
    if (result.status === "ok") setStep({ kind: "preview", items: result.data });
    else setFailure(errorText(t, "import", result.error));
  };
  const run = async (items: readonly PreviewItemView[]) => {
    setBusy(true);
    setFailure(null);
    const chosen: ItemRef[] = items.filter((item) => replace.has(itemKey(item.item))).map((item) => item.item);
    const result = await commands.importConnections(path, take(passphrase.current), chosen);
    setBusy(false);
    if (result.status === "ok") setStep({ kind: "done", report: result.data });
    else setFailure(errorText(t, "import", result.error));
  };
  return (
    <Dialog title={t("transfer.importTitle")} size="md" onCancel={onClose}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          if (step.kind === "choose") void read();
          else if (step.kind === "preview") void run(step.items);
        }}
      >
        <div className="field" hidden={step.kind !== "choose"}>
          <label htmlFor={`${id}-path`}>{t("transfer.file")}</label>
          <input
            id={`${id}-path`}
            className="input input-code"
            data-autofocus
            spellCheck={false}
            autoComplete="off"
            value={path}
            onChange={(event) => setPath(event.target.value)}
          />
        </div>
        <div className="field" hidden={step.kind !== "choose"}>
          <label htmlFor={`${id}-pass`}>{t("transfer.passphrase")}</label>
          <input id={`${id}-pass`} ref={passphrase} className="input" type="password" autoComplete="off" />
        </div>
        {step.kind === "preview" && (
          <ul className="transfer-list">
            {step.items.map((item) => (
              <li key={itemKey(item.item)} className="transfer-item">
                <span className="transfer-name">{t(itemLabelKey(item.item.kind), { name: item.item.name })}</span>
                <span className="transfer-state">{previewText(t, item.state)}</span>
                {item.host !== null && <span className="transfer-host">{t("transfer.connectsTo", { host: item.host })}</span>}
                {item.forwardsAgent && item.state.kind !== "refused" && (
                  <span className="transfer-warning">{t("transfer.forwardsAgent")}</span>
                )}
                {item.state.kind === "exists" && (
                  <label className="check-field">
                    <input
                      type="checkbox"
                      className="checkbox"
                      checked={replace.has(itemKey(item.item))}
                      onChange={(event) => {
                        const key = itemKey(item.item);
                        setReplace((now) => {
                          const next = new Set(now);
                          if (event.target.checked) next.add(key);
                          else next.delete(key);
                          return next;
                        });
                      }}
                    />
                    <span className="check-text">{t("transfer.replace")}</span>
                  </label>
                )}
              </li>
            ))}
          </ul>
        )}
        {step.kind === "done" && (
          <ul className="transfer-list" role="status">
            {step.report.map((item) => (
              <li key={itemKey(item.item)} className="transfer-item">
                <span className="transfer-name">{t(itemLabelKey(item.item.kind), { name: item.item.name })}</span>
                <span className="transfer-state">{outcomeText(t, item.outcome)}</span>
                {clearedHere(item.cleared, "server").map((line) => (
                  <span key={line.key} className="transfer-host">
                    {sayText(t, line)}
                  </span>
                ))}
                {item.passwordsLeft.length > 0 && (
                  <span className="transfer-host">{t("left.unusedPasswords", { entries: item.passwordsLeft.join(", ") })}</span>
                )}
              </li>
            ))}
          </ul>
        )}
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onClose}>
            {step.kind === "done" ? t("dialog.close") : t("dialog.cancel")}
          </button>
          {step.kind === "choose" && (
            <button type="submit" className="button button-primary" disabled={busy || path.trim() === ""}>
              {t("transfer.readFile")}
            </button>
          )}
          {step.kind === "preview" && (
            <button type="submit" className="button button-primary" disabled={busy}>
              {t("transfer.importAction")}
            </button>
          )}
        </div>
      </form>
    </Dialog>
  );
}
