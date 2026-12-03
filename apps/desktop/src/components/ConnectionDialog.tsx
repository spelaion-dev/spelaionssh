import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuthMethodItem, ConnectionKeyItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { type AuthChoice, defaultPort, type Form, type FormProblem, fieldsOf } from "../connections";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** What the dialog does: add a connection, or edit one, starting from its own values. */
export type ConnectionDialogMode =
  | { readonly kind: "add" }
  | { readonly kind: "edit"; readonly key: ConnectionKeyItem_Serialize; readonly fileAuth: readonly AuthMethodItem[] | null };

/** The connection's form (CONN-1): name, protocol, host, port, user and authentication. The
 *  configuration writes the file and says what is wrong with it; the form only asks for a host
 *  and a port that is a port. `onSaved` gets the saved connection's key. */
export function ConnectionDialog({
  mode,
  initial,
  onCancel,
  onSaved,
}: {
  mode: ConnectionDialogMode;
  initial: Form;
  onCancel: () => void;
  onSaved: (key: ConnectionKeyItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  const [form, setForm] = useState<Form>(initial);
  const [problem, setProblem] = useState<FormProblem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const id = useId();
  const field = (name: string) => `${id}-${name}`;
  const set = <K extends keyof Form>(name: K, value: Form[K]) => {
    setForm((current) => ({ ...current, [name]: value }));
    if (problem?.field === name) setProblem(null);
  };
  const ssh = form.protocol === "ssh";

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    const checked = fieldsOf(form, mode.kind === "edit" ? mode.fileAuth : null);
    if ("problem" in checked) {
      setProblem(checked.problem);
      document.getElementById(field(checked.problem.field))?.focus();
      return;
    }
    setSaving(true);
    setFailure(null);
    if (mode.kind === "add") {
      const result = await commands.addConnection(checked.ok);
      setSaving(false);
      if (result.status === "ok") onSaved(result.data);
      else setFailure(errorText(t, "save", result.error));
    } else {
      const result = await commands.editConnection(mode.key, checked.ok);
      setSaving(false);
      if (result.status === "ok") onSaved(mode.key);
      else setFailure(errorText(t, "save", result.error));
    }
  };

  const authChoices: { value: AuthChoice; label: string }[] = [
    { value: "default", label: t("connectionDialog.authDefault") },
    { value: "agent", label: t("connectionDialog.authAgent") },
    { value: "key", label: t("connectionDialog.authKey") },
    { value: "password", label: t("connectionDialog.authPassword") },
    { value: "keyboardInteractive", label: t("connectionDialog.authKeyboard") },
  ];
  if (form.auth === "asFile") authChoices.push({ value: "asFile", label: t("connectionDialog.authAsFile") });

  return (
    <Dialog
      title={mode.kind === "add" ? t("connectionDialog.addTitle") : t("connectionDialog.editTitle")}
      size="md"
      onCancel={onCancel}
    >
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        <div className="field">
          <label htmlFor={field("name")}>{t("connectionDialog.name")}</label>
          <input
            id={field("name")}
            className="input"
            data-autofocus
            autoComplete="off"
            spellCheck={false}
            value={form.name}
            onChange={(event) => set("name", event.target.value)}
            aria-describedby={field("name-help")}
          />
          <p id={field("name-help")} className="field-help">
            {t("connectionDialog.nameHelp")}
          </p>
        </div>
        <div className="field">
          <label htmlFor={field("protocol")}>{t("connectionDialog.protocol")}</label>
          <select
            id={field("protocol")}
            className="input"
            value={form.protocol}
            onChange={(event) => set("protocol", event.target.value === "telnet" ? "telnet" : "ssh")}
          >
            <option value="ssh">{t("protocols.ssh")}</option>
            <option value="telnet">{t("protocols.telnet")}</option>
          </select>
        </div>
        <div className="field-row">
          <div className="field field-grow">
            <label htmlFor={field("host")}>{t("connectionDialog.host")}</label>
            <input
              id={field("host")}
              className="input input-code"
              autoComplete="off"
              spellCheck={false}
              value={form.host}
              onChange={(event) => set("host", event.target.value)}
              aria-invalid={problem?.field === "host"}
              aria-describedby={problem?.field === "host" ? field("host-error") : undefined}
            />
            {problem?.field === "host" && (
              <p id={field("host-error")} className="field-error">
                <Icon name="error" />
                {t("connectionDialog.hostRequired")}
              </p>
            )}
          </div>
          <div className="field field-port">
            <label htmlFor={field("port")}>{t("connectionDialog.port")}</label>
            <input
              id={field("port")}
              className="input input-code"
              inputMode="numeric"
              autoComplete="off"
              placeholder={String(defaultPort(form.protocol))}
              value={form.port}
              onChange={(event) => set("port", event.target.value)}
              aria-invalid={problem?.field === "port"}
              aria-describedby={problem?.field === "port" ? field("port-error") : undefined}
            />
          </div>
        </div>
        {problem?.field === "port" && (
          <p id={field("port-error")} className="field-error">
            <Icon name="error" />
            {t("connectionDialog.portInvalid")}
          </p>
        )}
        {ssh ? (
          <>
            <div className="field">
              <label htmlFor={field("user")}>{t("connectionDialog.user")}</label>
              <input
                id={field("user")}
                className="input input-code"
                autoComplete="off"
                spellCheck={false}
                value={form.user}
                onChange={(event) => set("user", event.target.value)}
                aria-describedby={field("user-help")}
              />
              <p id={field("user-help")} className="field-help">
                {t("connectionDialog.userHelp")}
              </p>
            </div>
            <div className="field">
              <label htmlFor={field("auth")}>{t("connectionDialog.auth")}</label>
              <select
                id={field("auth")}
                className="input"
                value={form.auth}
                onChange={(event) => {
                  const choice = authChoices.find((c) => c.value === event.target.value);
                  if (choice) set("auth", choice.value);
                }}
              >
                {authChoices.map((choice) => (
                  <option key={choice.value} value={choice.value}>
                    {choice.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="field">
              <label htmlFor={field("key")}>{t("connectionDialog.identityFile")}</label>
              <input
                id={field("key")}
                className="input input-code"
                autoComplete="off"
                spellCheck={false}
                value={form.identityFile}
                onChange={(event) => set("identityFile", event.target.value)}
                aria-describedby={field("key-help")}
              />
              <p id={field("key-help")} className="field-help">
                {t("connectionDialog.identityFileHelp")}
              </p>
            </div>
          </>
        ) : (
          <>
            {/* TERM-9: the editor says that Telnet is not encrypted. */}
            <p className="dialog-warning">
              <Icon name="unencrypted" />
              <span>{t("connectionDialog.telnetUnencrypted")}</span>
            </p>
            <p className="dialog-note">{t("connectionDialog.telnetNote")}</p>
          </>
        )}
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={saving}>
            {mode.kind === "add" ? t("connectionDialog.add") : t("connectionDialog.save")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
