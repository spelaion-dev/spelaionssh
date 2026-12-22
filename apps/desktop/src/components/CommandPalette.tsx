import { type KeyboardEvent, type MouseEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AtHand } from "../atHand";
import { type ConnectionItem_Serialize, type ConnectionKeyItem_Serialize, commands } from "../bindings";
import { type Connection, displayName, keyText } from "../connections";
import { type CommandId, filtered, keysText, needsTab, onMac, shownKeys } from "../keymap";
import { type PointerAt, pointerMoved } from "../pointer";
import { matchingOffered, type Offered, offeredKey } from "../snippets";
import { paletteEntries, setupText, toolName } from "../tools";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** One line of the palette: a server at hand, a command, or a server opened in one of its
 *  tools. */
type Entry =
  | { readonly kind: "server"; readonly id: string; readonly connection: Connection; readonly pinned: boolean }
  | { readonly kind: "command"; readonly id: string; readonly command: CommandId }
  | {
      readonly kind: "tool";
      readonly id: string;
      readonly title: string;
      readonly key: ConnectionKeyItem_Serialize;
      readonly tool: string;
      readonly missing: string | null;
    }
  | { readonly kind: "snippet"; readonly id: string; readonly snippet: Offered };

/** The command palette (SSH-47, WORK-7): every command of the app this machine can run, found
 *  by the words typed, each with its keys. Before anything is typed, the pinned and recent
 *  servers come first (SSH-137), each opened as from the side panel. Once something is typed,
 *  the servers' tools that match follow the commands (SSH-128): "Open web-1 in Remote Desktop".
 *  The arrows move, bringing the one selected into sight (SSH-354), Enter runs it, Escape closes.
 *  A command that needs a tab says so while there is none. */
export function CommandPalette({
  hasTab,
  hidden,
  atHand,
  onCancel,
  onRun,
  onTool,
  onOpenServer,
  snippets,
  onSnippet,
}: {
  hasTab: boolean;
  /** Commands this machine has nothing for, left out (this machine's containers without an
   *  engine, SSH-183). */
  hidden: readonly CommandId[];
  /** The pinned and recent servers, shown while nothing is typed. */
  atHand: AtHand;
  onCancel: () => void;
  onRun: (id: CommandId) => void;
  onTool: (key: ConnectionKeyItem_Serialize, tool: string) => void;
  onOpenServer: (connection: Connection) => void;
  /** The person's snippets (SSH-73), then the trusted team folders' (ADR-031): once something
   *  is typed, those whose names match follow, each opening its dialog to choose where it goes. */
  snippets: readonly Offered[];
  onSnippet: (snippet: Offered) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const pointer = useRef<PointerAt | null>(null);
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
  const shownTool = (name: string, builtIn: boolean) => {
    const named = toolName(name, builtIn);
    return t(named.key, { ...named.values });
  };
  const servers: Entry[] =
    query.trim() === ""
      ? [
          ...atHand.pinned.map((connection): Entry => ({ kind: "server", id: `pinned-${keyText(connection.key)}`, connection, pinned: true })),
          ...atHand.recent.map((connection): Entry => ({ kind: "server", id: `recent-${keyText(connection.key)}`, connection, pinned: false })),
        ]
      : [];
  const rest: Entry[] = [
    ...filtered(query, title)
      .filter((command) => !hidden.includes(command.id))
      .map((command): Entry => ({ kind: "command", id: command.id, command: command.id })),
    ...paletteEntries(connections, query, displayName, (tool) => shownTool(tool.name, tool.builtIn)).map((entry): Entry => {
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
    ...(query.trim() === "" ? [] : matchingOffered(snippets, query)).map((snippet): Entry => ({ kind: "snippet", id: offeredKey(snippet), snippet })),
  ];
  const found = [...servers, ...rest];
  const index = Math.min(selected, Math.max(found.length - 1, 0));
  const usable = (entry: Entry) => {
    switch (entry.kind) {
      case "server":
        return true;
      case "command":
        return hasTab || !needsTab(entry.command);
      case "tool":
        return entry.missing === null;
      case "snippet":
        return true;
      default: {
        const unknown: never = entry;
        return unknown;
      }
    }
  };
  const optionId = (entry: Entry) => `${id}-${entry.kind}-${entry.id.replace(/[^A-Za-z0-9_-]/g, "_")}`;
  const run = (entry: Entry) => {
    if (!usable(entry)) return;
    switch (entry.kind) {
      case "server":
        onOpenServer(entry.connection);
        return;
      case "command":
        onRun(entry.command);
        return;
      case "tool":
        onTool(entry.key, entry.tool);
        return;
      case "snippet":
        onSnippet(entry.snippet);
        return;
      default: {
        const unknown: never = entry;
        return unknown;
      }
    }
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      const next = (index + step + found.length) % Math.max(found.length, 1);
      setSelected(next);
      const entry = found[next];
      if (entry) document.getElementById(optionId(entry))?.scrollIntoView({ block: "nearest" });
    } else if (event.key === "Enter") {
      event.preventDefault();
      const entry = found[index];
      if (entry) run(entry);
    }
  };
  const line = (entry: Entry, at: number) => {
    const enabled = usable(entry);
    const common = {
      id: optionId(entry),
      role: "option",
      "aria-selected": at === index,
      "aria-disabled": enabled ? undefined : true,
      className: at === index ? "palette-item palette-item-selected" : "palette-item",
      // Only a pointer that moves selects: the list also scrolls under a resting one.
      onMouseMove: ({ screenX, screenY }: MouseEvent) => {
        const moved = pointerMoved(pointer.current, { screenX, screenY });
        pointer.current = { screenX, screenY };
        if (moved) setSelected(at);
      },
      onClick: () => run(entry),
    } as const;
    switch (entry.kind) {
      case "server": {
        const listing = entry.connection.listing;
        return (
          <li key={`${entry.kind}-${entry.id}`} {...common}>
            <Icon name={entry.pinned ? "pin" : "recent"} />
            <span className="palette-title">{t("palette.openServer", { name: displayName(entry.connection) })}</span>
            {listing.kind === "server" && <span className="palette-keys">{listing.host}</span>}
          </li>
        );
      }
      case "command":
        return (
          <li key={`${entry.kind}-${entry.id}`} {...common}>
            <span className="palette-title">{title(entry.command)}</span>
            <span className="palette-keys">{enabled ? shownKeys(entry.command) : t("palette.unavailable")}</span>
          </li>
        );
      case "tool":
        return (
          <li key={`${entry.kind}-${entry.id}`} {...common}>
            <span className="palette-title">{entry.title}</span>
            <span className="palette-keys">{entry.missing ?? ""}</span>
          </li>
        );
      case "snippet":
        return (
          <li key={`${entry.kind}-${entry.id}`} {...common}>
            <span className="palette-title">
              {entry.snippet.kind === "own"
                ? t("snippets.paletteEntry", { name: entry.snippet.snippet.name })
                : t("snippets.paletteTeamEntry", { name: entry.snippet.snippet.name, folder: entry.snippet.snippet.folderName })}
            </span>
            <span className="palette-keys">{entry.snippet.kind === "own" && entry.snippet.snippet.keys ? keysText(entry.snippet.snippet.keys, onMac()) : ""}</span>
          </li>
        );
      default: {
        const unknown: never = entry;
        return unknown;
      }
    }
  };
  return (
    <Dialog title={t("palette.title")} size="md" onCancel={onCancel}>
      <input
        className="input palette-search"
        data-autofocus
        role="combobox"
        aria-expanded={found.length > 0}
        aria-controls={found.length > 0 ? `${id}-list` : undefined}
        aria-activedescendant={found[index] ? optionId(found[index]) : undefined}
        aria-label={t("palette.search")}
        placeholder={t("palette.search")}
        value={query}
        spellCheck={false}
        onChange={(event) => {
          setQuery(event.target.value);
          setSelected(0);
          if (list.current) list.current.scrollTop = 0;
        }}
        onKeyDown={onKey}
      />
      {found.length === 0 ? (
        <p className="field-help">{t("palette.none")}</p>
      ) : (
        <ul ref={list} id={`${id}-list`} className="palette-list" role="listbox" aria-label={t("palette.title")}>
          {servers.length > 0 && (
            <li role="presentation" className="palette-group">
              {t("palette.servers")}
            </li>
          )}
          {servers.map((entry, at) => line(entry, at))}
          {servers.length > 0 && rest.length > 0 && (
            <li role="presentation" className="palette-group">
              {t("palette.commandsGroup")}
            </li>
          )}
          {rest.map((entry, at) => line(entry, servers.length + at))}
        </ul>
      )}
    </Dialog>
  );
}
