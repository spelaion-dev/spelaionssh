import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { HighlightRuleItem, ToneItem } from "../bindings";
import { type PatternProblem, patternProblem, ruleId } from "../highlight";
import { Dialog } from "./Dialog";
import { SelectField, TextField } from "./Fields";
import { Icon } from "./Icons";

const TONES: readonly ToneItem[] = ["red", "amber", "green", "blue", "neutral"];

/** The rule being edited: a new one, or the one of that id. */
type Editing = { readonly id: string | null; readonly text: string; readonly kind: HighlightRuleItem["kind"]; readonly tone: ToneItem };

/** Settings' Highlighting (SSH-306, TERM-14): the words and patterns that stand out in a
 *  session's output. Each is turned on or off, changed, deleted and added here; the ones on are
 *  every session's, but for a server or a folder that names its own. `save` keeps the whole
 *  list, and answers why it could not. */
export function HighlightPage({
  rules,
  save,
}: {
  rules: readonly HighlightRuleItem[];
  save: (rules: HighlightRuleItem[]) => Promise<string | null>;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [editing, setEditing] = useState<Editing | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<HighlightRuleItem | null>(null);

  const toneName = (tone: ToneItem) => t(`highlight.tones.${tone}`);
  const patternSaid = (why: PatternProblem) => t(`highlight.patternProblem.${why.kind}`, { position: why.at + 1 });
  const change = (next: Partial<Editing>) => {
    if (editing !== null) setEditing({ ...editing, ...next });
    setProblem(null);
  };
  const close = () => {
    setEditing(null);
    setProblem(null);
  };
  const keep = async (next: HighlightRuleItem[]) => {
    const refused = await save(next);
    setFailure(refused);
    return refused === null;
  };
  const submit = async () => {
    if (editing === null) return;
    const { text, kind, tone } = editing;
    if (text.trim() === "") {
      setProblem(t("highlight.textRequired"));
      return;
    }
    const why = kind === "pattern" ? patternProblem(text) : null;
    if (why !== null) {
      setProblem(patternSaid(why));
      return;
    }
    const taken = rules.map((rule) => rule.id);
    const saved = await keep(
      editing.id === null
        ? [...rules, { id: ruleId(text, taken), text, kind, tone, on: true }]
        : rules.map((rule) => (rule.id === editing.id ? { ...rule, text, kind, tone } : rule)),
    );
    if (saved) close();
  };

  return (
    <div className="agents">
      <p className="field-help">{t("highlight.intro")}</p>
      {failure !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      {editing !== null && (
        <fieldset className="tool-own" aria-label={editing.id === null ? t("highlight.new") : t("highlight.editing")}>
          <SelectField
            id={`${id}-kind`}
            label={t("highlight.kind")}
            value={editing.kind}
            options={[
              { value: "word", label: t("highlight.word") },
              { value: "pattern", label: t("highlight.pattern") },
            ]}
            onChange={(kind) => change({ kind })}
          />
          <TextField
            id={`${id}-text`}
            label={editing.kind === "word" ? t("highlight.word") : t("highlight.pattern")}
            value={editing.text}
            onChange={(text) => change({ text })}
            error={problem}
            help={editing.kind === "word" ? t("highlight.wordHelp") : t("highlight.patternHelp")}
            code
            autoFocus
          />
          <SelectField
            id={`${id}-tone`}
            label={t("highlight.tone")}
            value={editing.tone}
            options={TONES.map((tone) => ({ value: tone, label: toneName(tone) }))}
            onChange={(tone) => change({ tone })}
          />
          <div className="tool-actions">
            <button type="button" className="button" onClick={close}>
              {t("dialog.cancel")}
            </button>
            <button type="button" className="button button-primary" onClick={() => void submit()}>
              {t("highlight.save")}
            </button>
          </div>
        </fieldset>
      )}
      <div>
        <button
          type="button"
          className="button"
          disabled={editing !== null}
          onClick={() => {
            setEditing({ id: null, text: "", kind: "word", tone: "red" });
            setProblem(null);
          }}
        >
          <Icon name="add" />
          {t("highlight.add")}
        </button>
      </div>
      {rules.length === 0 && <p className="field-help">{t("highlight.none")}</p>}
      <ul className="host-list" aria-label={t("highlight.rules")}>
        {rules.map((rule) => {
          const why = rule.kind === "pattern" ? patternProblem(rule.text) : null;
          return (
            <li key={rule.id} className="host-row">
              <input
                id={`${id}-on-${rule.id}`}
                type="checkbox"
                className="checkbox"
                checked={rule.on}
                onChange={(event) => void keep(rules.map((other) => (other.id === rule.id ? { ...other, on: event.target.checked } : other)))}
              />
              <span className="host-text">
                <label htmlFor={`${id}-on-${rule.id}`}>
                  <code className={`highlight-sample tone-${rule.tone}`}>{rule.text}</code>
                </label>
                <span className="host-where">
                  {t("highlight.about", { kind: rule.kind === "word" ? t("highlight.word") : t("highlight.pattern"), tone: toneName(rule.tone) })}
                </span>
                {why !== null && (
                  <span className="host-problem">
                    <Icon name="error" />
                    <span>{patternSaid(why)}</span>
                  </span>
                )}
              </span>
              <button
                type="button"
                className="button"
                aria-label={t("highlight.edit", { text: rule.text })}
                disabled={editing !== null}
                onClick={() => {
                  setEditing({ id: rule.id, text: rule.text, kind: rule.kind, tone: rule.tone });
                  setProblem(null);
                }}
              >
                {t("highlight.editShort")}
              </button>
              <button
                type="button"
                className="icon-button"
                aria-label={t("highlight.delete", { text: rule.text })}
                title={t("highlight.delete", { text: rule.text })}
                disabled={editing !== null}
                onClick={() => setDeleting(rule)}
              >
                <Icon name="remove" />
              </button>
            </li>
          );
        })}
      </ul>
      {deleting !== null && (
        <Dialog title={t("highlight.deleteTitle")} size="sm" onCancel={() => setDeleting(null)}>
          <p className="dialog-text">{t("highlight.deleteBody", { text: deleting.text })}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setDeleting(null)}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                const gone = deleting.id;
                setDeleting(null);
                void keep(rules.filter((rule) => rule.id !== gone));
              }}
            >
              {t("highlight.deleteConfirm")}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
