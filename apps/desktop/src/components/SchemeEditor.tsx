import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SchemeColors, SchemeItem } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { ANSI_NAMES, duplicateOf, isColor } from "../schemes";
import { Icon } from "./Icons";

/** The color schemes (SSH-49), as WinSSHTerm's "Color Scheme" with its "Edit": the app's and
 *  the person's, one chosen to look at; a scheme is duplicated and its colors changed, the
 *  result shown as it is edited, in the preview here and in every open session that uses it
 *  (`onDraft`); "Save scheme" keeps it in the personal folder's `ssh/schemes/`. */
export function SchemeEditor({
  schemes,
  onDraft,
  onSaved,
}: {
  schemes: readonly SchemeItem[];
  /** A scheme as it is being edited: open sessions that use it show it at once. */
  onDraft: (id: string, colors: SchemeColors) => void;
  /** The schemes changed on disk: read them again. */
  onSaved: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [chosen, setChosen] = useState<string>(schemes[0]?.id ?? "light");
  const [failure, setFailure] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const scheme = schemes.find((candidate) => candidate.id === chosen) ?? schemes[0];
  if (!scheme) return null;
  const colors = scheme.colors;

  const change = (next: Partial<SchemeColors>) => {
    setDirty(true);
    onDraft(scheme.id, { ...colors, ...next });
  };
  const setAnsi = (index: number, value: string) => {
    const ansi = [...colors.ansi];
    ansi[index] = value;
    change({ ansi });
  };
  const duplicate = async () => {
    const copy = duplicateOf(scheme, schemes.map((s) => s.id), t("schemes.copyName", { name: colors.name }));
    const result = await commands.saveColorScheme(copy.id, copy.colors);
    if (result.status === "error") {
      setFailure(errorText(t, "saveScheme", result.error));
      return;
    }
    setFailure(null);
    onSaved();
    setChosen(copy.id);
  };
  const save = async () => {
    const result = await commands.saveColorScheme(scheme.id, colors);
    if (result.status === "error") setFailure(errorText(t, "saveScheme", result.error));
    else {
      setFailure(null);
      setDirty(false);
      onSaved();
    }
  };
  const remove = async () => {
    const result = await commands.deleteColorScheme(scheme.id);
    if (result.status === "error") setFailure(errorText(t, "deleteScheme", result.error));
    else {
      setFailure(null);
      setChosen("light");
      onSaved();
    }
  };
  const revert = () => {
    setDirty(false);
    onSaved();
  };

  // A color field: the system's picker for #rrggbb, the text for the alpha of #rrggbbaa.
  const colorField = (key: string, label: string, value: string, onChange: (value: string) => void) => (
    <div className="scheme-color" key={key}>
      <input
        type="color"
        className="scheme-swatch"
        aria-label={label}
        disabled={scheme.builtin}
        value={value.slice(0, 7)}
        onChange={(event) => onChange(event.target.value + value.slice(7))}
      />
      <label className="scheme-color-label" htmlFor={`${id}-${key}`}>
        {label}
      </label>
      <input
        id={`${id}-${key}`}
        className="input input-code scheme-hex"
        disabled={scheme.builtin}
        value={value}
        spellCheck={false}
        aria-invalid={isColor(value) ? undefined : true}
        onChange={(event) => onChange(event.target.value.trim())}
      />
    </div>
  );

  return (
    <div className="scheme-editor">
      <div className="field-row field-row-end">
        <div className="field field-grow">
          <label htmlFor={`${id}-scheme`}>{t("schemes.scheme")}</label>
          <select
            id={`${id}-scheme`}
            className="input"
            value={scheme.id}
            onChange={(event) => {
              if (dirty) revert();
              setChosen(event.target.value);
            }}
          >
            {schemes.map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {candidate.builtin ? t("schemes.builtinName", { name: candidate.colors.name }) : candidate.colors.name}
              </option>
            ))}
          </select>
        </div>
        <button type="button" className="button" onClick={() => void duplicate()}>
          {t("schemes.duplicate")}
        </button>
      </div>
      <p className="field-help">{scheme.builtin ? t("schemes.builtinHelp") : t("schemes.ownHelp", { id: scheme.id })}</p>

      {/* The result as it is edited: the scheme's text, cursor, selection and its 16 colors. */}
      <div
        className="scheme-preview"
        style={{ background: colors.background, color: colors.foreground }}
        aria-label={t("schemes.preview")}
        role="img"
      >
        <div className="scheme-preview-line">
          <span>{t("schemes.previewPrompt")}</span>
          <span className="scheme-preview-cursor" style={{ background: colors.cursor }} />
        </div>
        <div className="scheme-preview-line">
          <span style={{ background: colors.selection }}>{t("schemes.previewSelected")}</span>
        </div>
        <div className="scheme-preview-line">
          {colors.ansi.map((color, index) => (
            <span key={ANSI_NAMES[index]} className="scheme-preview-chip" style={{ color }} />
          ))}
        </div>
      </div>

      {!scheme.builtin && (
        <>
          <div className="field">
            <label htmlFor={`${id}-name`}>{t("schemes.name")}</label>
            <input
              id={`${id}-name`}
              className="input"
              value={colors.name}
              onChange={(event) => change({ name: event.target.value })}
            />
          </div>
          <div className="scheme-colors">
            {colorField("background", t("schemes.background"), colors.background, (v) => change({ background: v }))}
            {colorField("foreground", t("schemes.foreground"), colors.foreground, (v) => change({ foreground: v }))}
            {colorField("cursor", t("schemes.cursor"), colors.cursor, (v) => change({ cursor: v }))}
            {colorField("selection", t("schemes.selection"), colors.selection, (v) => change({ selection: v }))}
            {ANSI_NAMES.map((name, index) =>
              colorField(name, t(`schemes.ansi.${name}`), colors.ansi[index] ?? colors.foreground, (v) => setAnsi(index, v)),
            )}
          </div>
        </>
      )}
      {failure !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      {!scheme.builtin && confirmDelete && (
        <div className="dialog-warning scheme-confirm" role="alertdialog" aria-label={t("schemes.deleteTitle")}>
          <span>{t("schemes.deleteBody", { name: colors.name })}</span>
          <button type="button" className="button" data-autofocus onClick={() => setConfirmDelete(false)}>
            {t("dialog.cancel")}
          </button>
          <button
            type="button"
            className="button button-danger"
            onClick={() => {
              setConfirmDelete(false);
              void remove();
            }}
          >
            {t("schemes.deleteConfirm")}
          </button>
        </div>
      )}
      {!scheme.builtin && (
        <div className="scheme-actions">
          <button type="button" className="button" onClick={() => setConfirmDelete(true)}>
            {t("schemes.delete")}
          </button>
          <button type="button" className="button" disabled={!dirty} onClick={revert}>
            {t("schemes.revert")}
          </button>
          <button type="button" className="button button-primary" disabled={!dirty} onClick={() => void save()}>
            {t("schemes.save")}
          </button>
        </div>
      )}
    </div>
  );
}
