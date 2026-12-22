import { useTranslation } from "react-i18next";
import type { HighlightRuleItem, InheritedItem } from "../bindings";
import type { HighlightChoice } from "../connections";
import { SelectField } from "./Fields";

/** Which of the person's highlighting rules a server or a folder uses (TERM-14): a folder's
 *  above it, else the ones on in Settings; none; or the ones ticked here, whether they are on in
 *  Settings or not. One its file names that is not there any more is kept as it is. */
export function HighlightField({
  id,
  rules,
  choice,
  inherited,
  onChange,
}: {
  id: string;
  rules: readonly HighlightRuleItem[];
  choice: HighlightChoice;
  /** What a folder above it says: the rules' ids, and the file. */
  inherited: InheritedItem | null;
  onChange: (choice: HighlightChoice) => void;
}) {
  const { t } = useTranslation("shell");
  const above = inherited === null ? null : inherited.value.split(", ").filter((rule) => rule !== "");
  const nameOf = (rule: string) => rules.find((known) => known.id === rule)?.text ?? rule;
  const chosen = choice.kind === "chosen" ? choice.rules : [];
  return (
    <>
      <SelectField
        id={id}
        label={t("highlight.label")}
        value={choice.kind}
        options={[
          {
            value: "default",
            label:
              above === null
                ? t("highlight.asSettings")
                : t("editor.asFolders", { value: above.length === 0 ? t("highlight.nothing") : above.map(nameOf).join(", ") }),
          },
          { value: "none", label: t("highlight.nothing") },
          { value: "chosen", label: t("highlight.chosen") },
        ]}
        onChange={(kind) =>
          onChange(kind === "chosen" ? { kind, rules: above ?? rules.filter((rule) => rule.on).map((rule) => rule.id) } : { kind })
        }
        help={inherited ? t("editor.inheritedFrom", { file: inherited.from }) : t("highlight.fieldHelp")}
      />
      {choice.kind === "chosen" && (
        <fieldset className="method-list">
          <legend>{t("highlight.rules")}</legend>
          {rules.length === 0 && <p className="field-help">{t("highlight.none")}</p>}
          {rules.map((rule) => (
            <label key={rule.id} className="check-field">
              <input
                type="checkbox"
                className="checkbox"
                checked={chosen.includes(rule.id)}
                onChange={(event) =>
                  onChange({ kind: "chosen", rules: event.target.checked ? [...chosen, rule.id] : chosen.filter((other) => other !== rule.id) })
                }
              />
              <code className={`highlight-sample tone-${rule.tone}`}>{rule.text}</code>
            </label>
          ))}
        </fieldset>
      )}
    </>
  );
}
