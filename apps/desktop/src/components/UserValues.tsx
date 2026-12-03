import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { problemText } from "../problems";
import { type CommandError, commands, type StoredItem, type UserValuesItem_Serialize } from "../bindings";
import { errorText } from "../errorText";
import { Icon } from "./Icons";

type ValuesState =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly values: UserValuesItem_Serialize }
  | { readonly kind: "failed"; readonly message: string };

/** Settings → Variables and secrets (SSH-85, TEAM-2, TEAM-3): this person's `${user.*}`
 *  variables, to change or remove, and the named secrets their connections use, with whether
 *  the keychain holds each, to change or remove. A secret's value is never shown: a new one is
 *  read from its field when saved, the field emptied, and never enters React state. */
export function UserValues() {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<ValuesState>({ kind: "loading" });
  const [notice, setNotice] = useState<string | null>(null);

  const load = useCallback(async () => {
    const result = await commands.userValues();
    if (result.status === "ok") setState({ kind: "loaded", values: result.data });
    else setState({ kind: "failed", message: errorText(t, "readValues", result.error) });
  }, [t]);
  useEffect(() => {
    void load();
  }, [load]);

  /** Runs a change, then reads the values again; a refusal is said. */
  const run = async (action: "saveValues" | "forgetValue", change: Promise<{ status: "ok"; data: null } | { status: "error"; error: CommandError }>) => {
    setNotice(null);
    const result = await change;
    if (result.status === "error") setNotice(errorText(t, action, result.error));
    await load();
  };

  if (state.kind === "loading") return <p className="field-help">{t("values.loading")}</p>;
  if (state.kind === "failed") {
    return (
      <p className="settings-banner" role="alert">
        <Icon name="error" />
        <span>{state.message}</span>
      </p>
    );
  }
  const { variables, secrets, variablesProblem } = state.values;
  return (
    <>
      {notice !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{notice}</span>
        </p>
      )}
      <h4 className="values-heading">{t("values.variables")}</h4>
      <p className="field-help">{t("values.variablesHelp")}</p>
      {variablesProblem !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{t("values.variablesProblem", { detail: problemText(t, variablesProblem) })}</span>
        </p>
      )}
      {variables.length === 0 && variablesProblem === null && <p className="field-help">{t("values.noVariables")}</p>}
      {variables.map((variable) => (
        <VariableRow
          key={variable.name}
          name={variable.name}
          value={variable.value}
          onSave={(value) => void run("saveValues", commands.setVariable(variable.name, value))}
          onForget={() => void run("forgetValue", commands.forgetVariable(variable.name))}
        />
      ))}
      <h4 className="values-heading">{t("values.secrets")}</h4>
      <p className="field-help">{t("values.secretsHelp")}</p>
      {secrets.length === 0 && <p className="field-help">{t("values.noSecrets")}</p>}
      {secrets.map((secret) => (
        <SecretRow
          key={secret.entry}
          name={secret.name}
          stored={secret.stored}
          onSave={(value) => void run("saveValues", commands.setNamedSecret(secret.entry, value))}
          onForget={() => void run("forgetValue", commands.forgetNamedSecret(secret.entry))}
        />
      ))}
    </>
  );
}

function VariableRow({
  name,
  value,
  onSave,
  onForget,
}: {
  name: string;
  value: string;
  onSave: (value: string) => void;
  onForget: () => void;
}) {
  const { t } = useTranslation("shell");
  const [typed, setTyped] = useState(value);
  const id = useId();
  useEffect(() => setTyped(value), [value]);
  const changed = typed.trim() !== value && typed.trim() !== "";
  return (
    <div className="field">
      <label htmlFor={id}>{name}</label>
      <div className="values-row">
        <input
          id={id}
          className="input"
          spellCheck={false}
          autoComplete="off"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <button type="button" className="button" disabled={!changed} onClick={() => onSave(typed.trim())}>
          {t("values.change")}
        </button>
        <button type="button" className="button" onClick={onForget}>
          {t("values.remove")}
        </button>
      </div>
    </div>
  );
}

function storedText(t: (key: string) => string, stored: StoredItem): string {
  switch (stored) {
    case "kept":
      return t("values.kept");
    case "missing":
      return t("values.missing");
    case "unknown":
      return t("values.unknown");
    default: {
      const unknown: never = stored;
      return unknown;
    }
  }
}

function SecretRow({
  name,
  stored,
  onSave,
  onForget,
}: {
  name: string;
  stored: StoredItem;
  onSave: (value: string) => void;
  onForget: () => void;
}) {
  const { t } = useTranslation("shell");
  const field = useRef<HTMLInputElement>(null);
  const [typing, setTyping] = useState(false);
  const id = useId();
  const save = () => {
    const input = field.current;
    if (!input || input.value === "") return;
    const value = input.value;
    input.value = "";
    setTyping(false);
    onSave(value);
  };
  return (
    <div className="field">
      <label htmlFor={id}>
        {name} <span className="badge tone-neutral">{storedText(t, stored)}</span>
      </label>
      <div className="values-row">
        <input
          id={id}
          ref={field}
          className="input"
          type="password"
          autoComplete="off"
          placeholder={t("values.newSecret")}
          onChange={(event) => setTyping(event.target.value !== "")}
        />
        <button type="button" className="button" disabled={!typing} onClick={save}>
          {t("values.change")}
        </button>
        <button type="button" className="button" disabled={stored === "missing"} onClick={onForget}>
          {t("values.remove")}
        </button>
      </div>
    </div>
  );
}
