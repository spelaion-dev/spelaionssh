import { type FormEvent, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type ClusterKeyItem_Serialize, commands, type MissingValuesItem } from "../bindings";
import type { ConnectionKey } from "../connections";
import { errorText } from "../errorText";
import { typedVariables } from "../values";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** Whose values are asked: a connection's, or a cluster entry's (SSH-199), which names no
 *  secret. */
export type ValuesOf = { readonly kind: "connection"; readonly key: ConnectionKey } | { readonly kind: "cluster"; readonly key: ClusterKeyItem_Serialize };

/** Every value a connection or a cluster entry needs that the person has not given, asked
 *  together, once (SSH-85, TEAM-8): its `${user.*}` variables, saved in `user.toml`, and its
 *  named secrets, saved in the system keychain. A secret is read from its field when the person saves, the field emptied,
 *  and it never enters React state. Which values are asked and which are saved is the core's. */
export function MissingValues({
  of,
  name,
  missing,
  onCancel,
  onSaved,
}: {
  of: ValuesOf;
  name: string;
  missing: MissingValuesItem;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation("shell");
  const [variables, setVariables] = useState<Readonly<Record<string, string>>>({});
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const secretFields = useRef(new Map<string, HTMLInputElement>());
  const id = useId();
  const typed = typedVariables(missing.variables, variables);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (typed === null) return;
    const fields = missing.secrets.map((secret) => ({ entry: secret.entry, field: secretFields.current.get(secret.entry) }));
    if (fields.some(({ field }) => !field || field.value === "")) {
      setFailure(t("values.secretEmpty"));
      return;
    }
    const secrets = fields.map(({ entry, field }) => {
      const value = field?.value ?? "";
      if (field) field.value = "";
      return { entry, secret: value };
    });
    setSaving(true);
    setFailure(null);
    const result = of.kind === "connection" ? await commands.giveValues(of.key, typed, secrets) : await commands.giveClusterValues(of.key, typed);
    setSaving(false);
    if (result.status === "ok") onSaved();
    else setFailure(errorText(t, "saveValues", result.error));
  };

  return (
    <Dialog title={t("values.title", { name })} size="md" onCancel={onCancel}>
      <form className="form" onSubmit={(event) => void save(event)}>
        <p className="dialog-text">{t("values.intro")}</p>
        {missing.variables.map((variable, index) => (
          <div className="field" key={variable}>
            <label htmlFor={`${id}-var-${index}`}>{variable}</label>
            <input
              id={`${id}-var-${index}`}
              className="input"
              spellCheck={false}
              autoComplete="off"
              data-autofocus={index === 0 || undefined}
              value={variables[variable] ?? ""}
              onChange={(event) => setVariables((now) => ({ ...now, [variable]: event.target.value }))}
            />
          </div>
        ))}
        {missing.variables.length > 0 && <p className="field-help">{t("values.variablesHelp")}</p>}
        {missing.secrets.map((secret, index) => (
          <div className="field" key={secret.entry}>
            <label htmlFor={`${id}-secret-${index}`}>{secret.name}</label>
            <input
              id={`${id}-secret-${index}`}
              className="input"
              type="password"
              autoComplete="off"
              data-autofocus={(missing.variables.length === 0 && index === 0) || undefined}
              ref={(element) => {
                if (element) secretFields.current.set(secret.entry, element);
                else secretFields.current.delete(secret.entry);
              }}
            />
          </div>
        ))}
        {missing.secrets.length > 0 && <p className="field-help">{t("values.secretsHelp")}</p>}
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
          <button type="submit" className="button button-primary" disabled={saving || typed === null}>
            {t("values.save")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
