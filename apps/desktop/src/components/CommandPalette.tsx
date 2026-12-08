import { type KeyboardEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandId, filtered, needsTab, shownKeys } from "../keymap";
import { Dialog } from "./Dialog";

/** The command palette (SSH-47, WORK-7): every command of the app this machine can run, found
 *  by the words typed, each with its keys. The arrows move, Enter runs the one selected, Escape
 *  closes. A command that needs a tab says so while there is none. */
export function CommandPalette({
  hasTab,
  hidden,
  onCancel,
  onRun,
}: {
  hasTab: boolean;
  /** Commands this machine has nothing for, left out (this machine's containers without an
   *  engine, SSH-183). */
  hidden: readonly CommandId[];
  onCancel: () => void;
  onRun: (id: CommandId) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const title = (command: CommandId) => t(`palette.commands.${command}`);
  const found = filtered(query, title).filter((command) => !hidden.includes(command.id));
  const index = Math.min(selected, Math.max(found.length - 1, 0));
  const usable = (command: CommandId) => hasTab || !needsTab(command);
  const run = (command: CommandId) => {
    if (usable(command)) onRun(command);
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setSelected((index + step + found.length) % Math.max(found.length, 1));
    } else if (event.key === "Enter") {
      event.preventDefault();
      const command = found[index];
      if (command) run(command.id);
    }
  };
  return (
    <Dialog title={t("palette.title")} size="md" onCancel={onCancel}>
      <input
        className="input palette-search"
        data-autofocus
        role="combobox"
        aria-expanded="true"
        aria-controls={`${id}-list`}
        aria-activedescendant={found[index] ? `${id}-${found[index].id}` : undefined}
        aria-label={t("palette.search")}
        placeholder={t("palette.search")}
        value={query}
        spellCheck={false}
        onChange={(event) => {
          setQuery(event.target.value);
          setSelected(0);
        }}
        onKeyDown={onKey}
      />
      {found.length === 0 ? (
        <p className="field-help">{t("palette.none")}</p>
      ) : (
        <ul id={`${id}-list`} className="palette-list" role="listbox" aria-label={t("palette.title")}>
          {found.map((command, at) => {
            const keys = shownKeys(command.id);
            const enabled = usable(command.id);
            return (
              <li
                key={command.id}
                id={`${id}-${command.id}`}
                role="option"
                aria-selected={at === index}
                aria-disabled={enabled ? undefined : true}
                className={at === index ? "palette-item palette-item-selected" : "palette-item"}
                onMouseMove={() => setSelected(at)}
                onClick={() => run(command.id)}
              >
                <span className="palette-title">{title(command.id)}</span>
                <span className="palette-keys">{enabled ? keys : t("palette.unavailable")}</span>
              </li>
            );
          })}
        </ul>
      )}
    </Dialog>
  );
}
