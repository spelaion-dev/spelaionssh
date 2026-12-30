import { type ReactNode, useId } from "react";
import { useTranslation } from "react-i18next";
import type { AuthMethodItem } from "../bindings";
import { type AuthStep, movedStep } from "../connections";
import { Icon } from "./Icons";

/** A text field with its label above, its help or its error under it (docs/ui-guidelines.md,
 *  "Forms"). The texts arrive translated. */
export function TextField({
  id,
  label,
  value,
  onChange,
  placeholder,
  help,
  error,
  code = false,
  numeric = false,
  autoFocus = false,
  disabled = false,
  lines,
  className = "field",
}: {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string | undefined;
  help?: string | null | undefined;
  error?: string | null | undefined;
  code?: boolean;
  numeric?: boolean;
  autoFocus?: boolean;
  disabled?: boolean;
  /** A text of several lines, this many shown: one item per line. */
  lines?: number | undefined;
  className?: string;
}) {
  const described = error ? `${id}-error` : help ? `${id}-help` : undefined;
  const common = {
    id,
    className: code ? "input input-code" : "input",
    autoComplete: "off",
    spellCheck: false,
    placeholder,
    value,
    disabled,
    "data-autofocus": autoFocus ? true : undefined,
    "aria-invalid": error ? true : undefined,
    "aria-describedby": described,
  } as const;
  return (
    <div className={className}>
      <label htmlFor={id}>{label}</label>
      {lines === undefined ? (
        <input {...common} inputMode={numeric ? "numeric" : undefined} onChange={(event) => onChange(event.target.value)} />
      ) : (
        <textarea {...common} className={`${common.className} input-lines`} rows={lines} onChange={(event) => onChange(event.target.value)} />
      )}
      {error ? (
        <p id={`${id}-error`} className="field-error">
          <Icon name="error" />
          {error}
        </p>
      ) : (
        help && (
          <p id={`${id}-help`} className="field-help">
            {help}
          </p>
        )
      )}
    </div>
  );
}

/** A select with its label above and its help under it. */
export function SelectField<T extends string>({
  id,
  label,
  value,
  options,
  onChange,
  help,
}: {
  id: string;
  label: string;
  value: T;
  options: readonly { readonly value: T; readonly label: string }[];
  onChange: (value: T) => void;
  help?: string | null | undefined;
}) {
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <select
        id={id}
        className="input"
        value={value}
        onChange={(event) => {
          const chosen = options.find((option) => option.value === event.target.value);
          if (chosen) onChange(chosen.value);
        }}
        aria-describedby={help ? `${id}-help` : undefined}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      {help && (
        <p id={`${id}-help`} className="field-help">
          {help}
        </p>
      )}
    </div>
  );
}

/** A section of an editor: a heading that opens and closes it. Closed, it says why when its
 *  fields keep a folder's value or the default (`closedNote`). */
export function EditorSection({
  title,
  open,
  onToggle,
  closedNote,
  children,
}: {
  title: string;
  open: boolean;
  onToggle: () => void;
  closedNote: string | null;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className="editor-section" aria-labelledby={`${id}-title`}>
      <h3 className="editor-section-title" id={`${id}-title`}>
        <button
          type="button"
          className="editor-section-toggle"
          aria-expanded={open}
          aria-controls={`${id}-body`}
          onClick={onToggle}
        >
          <Icon name={open ? "chevronOpen" : "chevronClosed"} />
          <span>{title}</span>
          {!open && closedNote && <span className="editor-section-note">{closedNote}</span>}
        </button>
      </h3>
      {open && (
        <div id={`${id}-body`} className="editor-section-body">
          {children}
        </div>
      )}
    </section>
  );
}

/** The ways to authenticate as an ordered list: each tried when checked, in the list's order. */
export function MethodList({
  label,
  steps,
  onChange,
  error,
}: {
  label: string;
  steps: readonly AuthStep[];
  onChange: (steps: AuthStep[]) => void;
  error?: string | null | undefined;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const name = (method: AuthMethodItem) => methodName(t, method);
  return (
    <fieldset className="method-list" aria-describedby={error ? `${id}-error` : undefined}>
      <legend>{label}</legend>
      <ol>
        {steps.map((step, index) => (
          <li key={step.method} className="method-row">
            <label className="check-field">
              <input
                type="checkbox"
                className="checkbox"
                checked={step.on}
                onChange={(event) =>
                  onChange(steps.map((s, i) => (i === index ? { ...s, on: event.target.checked } : s)))
                }
              />
              <span>{name(step.method)}</span>
            </label>
            <button
              type="button"
              className="icon-button"
              aria-label={t("editor.moveUp", { item: name(step.method) })}
              title={t("editor.moveUp", { item: name(step.method) })}
              disabled={index === 0}
              onClick={() => onChange(movedStep(steps, index, -1))}
            >
              <Icon name="moveUp" />
            </button>
            <button
              type="button"
              className="icon-button"
              aria-label={t("editor.moveDown", { item: name(step.method) })}
              title={t("editor.moveDown", { item: name(step.method) })}
              disabled={index === steps.length - 1}
              onClick={() => onChange(movedStep(steps, index, 1))}
            >
              <Icon name="moveDown" />
            </button>
          </li>
        ))}
      </ol>
      {error && (
        <p id={`${id}-error`} className="field-error">
          <Icon name="error" />
          {error}
        </p>
      )}
    </fieldset>
  );
}

export function methodName(t: (key: string) => string, method: AuthMethodItem): string {
  switch (method) {
    case "agent":
      return t("connectionDialog.authAgent");
    case "key":
      return t("connectionDialog.authKey");
    case "password":
      return t("connectionDialog.authPassword");
    case "keyboardInteractive":
      return t("connectionDialog.authKeyboard");
    default: {
      const unknown: never = method;
      return unknown;
    }
  }
}
