import { type KeyboardEvent, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type ConnectionItem_Serialize, type ConnectionKeyItem_Serialize, commands } from "../bindings";
import { displayName } from "../connections";
import { type CommandId, filtered, needsTab, shownKeys } from "../keymap";
import { paletteEntries, setupText, toolName } from "../tools";
import { Dialog } from "./Dialog";

/** One line of the palette: a command, or a server opened in one of its tools. */
type Item =
  | { readonly kind: "command"; readonly id: CommandId; readonly title: string; readonly keys: string; readonly enabled: boolean }
  | {
      readonly kind: "tool";
      readonly id: string;
      readonly title: string;
      readonly key: ConnectionKeyItem_Serialize;
      readonly tool: string;
      readonly missing: string | null;
    };

/** The command palette (SSH-47, WORK-7): every command of the app this machine can run, found
 *  by the words typed, each with its keys. The arrows move, Enter runs the one selected, Escape
 *  closes. A command that needs a tab says so while there is none. Once something is typed, the
 *  servers' tools that match follow the commands (SSH-128): "Open web-1 in Remote Desktop". */
export function CommandPalette({
  hasTab,
  hidden,
  onCancel,
  onRun,
  onTool,
}: {
  hasTab: boolean;
  /** Commands this machine has nothing for, left out (this machine's containers without an
   *  engine, SSH-183). */
  hidden: readonly CommandId[];
  onCancel: () => void;
  onRun: (id: CommandId) => void;
  onTool: (key: ConnectionKeyItem_Serialize, tool: string) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const [connections, setConnections] = useState<readonly ConnectionItem_Serialize[]>([]);
  useEffect(() => {
    let gone = false;
    void commands.listConnections().then((result) => {
      if (!gone && result.status === "ok") setConnections(result.data.connections);
    });
    return () => {
      gone = true;
    };
  }, []);
  const title = (command: CommandId) => t(`palette.commands.${command}`);
  const usable = (command: CommandId) => hasTab || !needsTab(command);
  const shownTool = (name: string, builtIn: boolean) => {
    const named = toolName(name, builtIn);
    return t(named.key, { ...named.values });
  };
  const items: Item[] = [
    ...filtered(query, title)
      .filter((command) => !hidden.includes(command.id))
      .map(
      (command): Item => ({ kind: "command", id: command.id, title: title(command.id), keys: shownKeys(command.id), enabled: usable(command.id) }),
    ),
    ...paletteEntries(connections, query, displayName, (tool) => shownTool(tool.name, tool.builtIn)).map((entry): Item => {
      const missing = setupText(entry.tool.setup);
      return {
        kind: "tool",
        id: entry.id,
        title: t("tools.paletteEntry", { server: entry.server, tool: shownTool(entry.tool.name, entry.tool.builtIn) }),
        key: entry.key,
        tool: entry.tool.name,
        missing: missing === null ? null : t(missing.key, { ...missing.values }),
      };
    }),
  ];
  const index = Math.min(selected, Math.max(items.length - 1, 0));
  const run = (item: Item) => {
    switch (item.kind) {
      case "command":
        if (item.enabled) onRun(item.id);
        return;
      case "tool":
        if (item.missing === null) onTool(item.key, item.tool);
        return;
      default: {
        const unknown: never = item;
        return unknown;
      }
    }
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setSelected((index + step + items.length) % Math.max(items.length, 1));
    } else if (event.key === "Enter") {
      event.preventDefault();
      const item = items[index];
      if (item) run(item);
    }
  };
  const optionId = (item: Item) => `${id}-${item.kind}-${item.id.replace(/[^A-Za-z0-9_-]/g, "_")}`;
  return (
    <Dialog title={t("palette.title")} size="md" onCancel={onCancel}>
      <input
        className="input palette-search"
        data-autofocus
        role="combobox"
        aria-expanded="true"
        aria-controls={`${id}-list`}
        aria-activedescendant={items[index] ? optionId(items[index]) : undefined}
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
      {items.length === 0 ? (
        <p className="field-help">{t("palette.none")}</p>
      ) : (
        <ul id={`${id}-list`} className="palette-list" role="listbox" aria-label={t("palette.title")}>
          {items.map((item, at) => {
            const enabled = item.kind === "command" ? item.enabled : item.missing === null;
            const side = item.kind === "command" ? (enabled ? item.keys : t("palette.unavailable")) : (item.missing ?? "");
            return (
              <li
                key={`${item.kind}-${item.id}`}
                id={optionId(item)}
                role="option"
                aria-selected={at === index}
                aria-disabled={enabled ? undefined : true}
                className={at === index ? "palette-item palette-item-selected" : "palette-item"}
                onMouseMove={() => setSelected(at)}
                onClick={() => run(item)}
              >
                <span className="palette-title">{item.title}</span>
                <span className="palette-keys">{side}</span>
              </li>
            );
          })}
        </ul>
      )}
    </Dialog>
  );
}
