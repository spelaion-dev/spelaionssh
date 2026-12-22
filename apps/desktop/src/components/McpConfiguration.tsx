// The Configuration section of the MCP agents page (SSH-300), as SpelaionDB's (its ADR-033):
// setting SpelaionSSH's server up in the common AI clients. A thin adapter: the core finds each
// client's file, works the change out with every value that is not ours hidden, and writes only
// the change the person was shown; this section shows them and asks.
import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AiClientItem,
  McpChangeLineItem,
  McpClientChangeItem,
  McpClientItem_Serialize as McpClientItem,
  McpClientsItem_Serialize as McpClientsItem,
  McpClientStateItem_Serialize as McpClientStateItem,
} from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { reasonSaid } from "../reasons";
import { sayText } from "../sessionState";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { PageBanner, PagePanel } from "./FullPage";

/** A client's name as its maker writes it. */
function useClientName(): (client: AiClientItem) => string {
  const { t } = useTranslation("shell");
  return (client) => {
    switch (client) {
      case "claudeCode":
        return t("mcpPage.config.claudeCode");
      case "claudeDesktop":
        return t("mcpPage.config.claudeDesktop");
      case "codex":
        return t("mcpPage.config.codex");
      default: {
        const unknown: never = client;
        return unknown;
      }
    }
  };
}

/** Whether the client's button sets it up: not one already set up, nor one whose file is left
 *  alone. */
function canSetUp(state: McpClientStateItem): boolean {
  switch (state.kind) {
    case "noFile":
    case "notSetUp":
    case "otherCommand":
      return true;
    case "setUp":
    case "unreadable":
      return false;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The clients at the left, each with its state and its button; the chosen one's configuration
 *  at the right, to copy. `onSetUp` is called once a client's file is written. */
export function McpConfiguration({ onSetUp }: { onSetUp: () => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const nameOf = useClientName();
  const [listed, setListed] = useState<McpClientsItem | null>(null);
  const [selected, setSelected] = useState<AiClientItem>("claudeCode");
  const [change, setChange] = useState<McpClientChangeItem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const load = useCallback(() => {
    void commands.mcpClients().then((result) => {
      if (result.status === "ok") setListed(result.data);
      else setFailure(errorText(t, "readClients", result.error));
    });
  }, [t]);
  useEffect(load, [load]);

  const show = async (client: AiClientItem) => {
    setSelected(client);
    setFailure(null);
    setNotice(null);
    const result = await commands.mcpClientChange(client);
    if (result.status === "ok") setChange(result.data);
    else {
      setFailure(errorText(t, "setUpClient", result.error));
      load();
    }
  };
  const written = (client: AiClientItem, backup: string | null) => {
    setChange(null);
    setNotice(
      backup === null
        ? t("mcpPage.install.done", { client: nameOf(client) })
        : t("mcpPage.install.doneBackup", { client: nameOf(client), backup }),
    );
    load();
    onSetUp();
  };

  const current = listed?.clients.find(({ client }) => client === selected);
  return (
    <div className="mcp-configuration">
      {listed !== null && listed.program === null && (
        <PageBanner tone="warning" role="status">
          {t("mcpPage.config.programWillNotLast")}
        </PageBanner>
      )}
      {failure !== null && (
        <PageBanner tone="danger" role="alert">
          {failure}
        </PageBanner>
      )}
      {notice !== null && (
        <p className="mcp-notice" role="status">
          {notice}
        </p>
      )}
      {listed !== null && (
        <div className="mcp-configuration-panels">
          <PagePanel title={t("mcpPage.config.clients")} titleId={`${id}-clients`} className="mcp-clients">
            {listed.program !== null && (
              <p className="muted mcp-cli">
                {t("mcpPage.config.program")} <code>{listed.program}</code>
              </p>
            )}
            <ul className="page-list page-list-select mcp-client-list" aria-labelledby={`${id}-clients`}>
              {listed.clients.map((item) => (
                <li key={item.client}>
                  <ClientRow
                    item={item}
                    name={nameOf(item.client)}
                    selected={item.client === selected}
                    installable={listed.program !== null}
                    onSelect={() => setSelected(item.client)}
                    onInstall={() => void show(item.client)}
                  />
                </li>
              ))}
            </ul>
            <p className="muted page-panel-note">{t("agents.clientsHelp")}</p>
          </PagePanel>
          {current !== undefined && <Manual key={current.client} item={current} name={nameOf(current.client)} />}
        </div>
      )}
      {change !== null && (
        <ChangeDialog
          change={change}
          name={nameOf(change.client)}
          onClose={() => {
            setChange(null);
            // What refused the write, a file changed since, is what the rows now show.
            load();
          }}
          onWritten={(backup) => written(change.client, backup)}
        />
      )}
    </div>
  );
}

function ClientRow({
  item,
  name,
  selected,
  installable,
  onSelect,
  onInstall,
}: {
  item: McpClientItem;
  name: string;
  selected: boolean;
  installable: boolean;
  onSelect: () => void;
  onInstall: () => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <div className={selected ? "mcp-client-row selected" : "mcp-client-row"} role="group" aria-label={name} onClick={onSelect}>
      <div className="mcp-client-text">
        <div className="mcp-client-head">
          <button type="button" className="mcp-client-name" aria-pressed={selected} onClick={onSelect}>
            {name}
          </button>
          <ClientStateChip state={item.state} />
        </div>
        <code className="mcp-client-path">{item.file}</code>
        {item.state.kind === "unreadable" && <p className="mcp-client-problem">{sayText(t, reasonSaid(item.state.reason))}</p>}
      </div>
      <button
        type="button"
        className="button"
        disabled={!installable || !canSetUp(item.state)}
        onClick={(event) => {
          event.stopPropagation();
          onInstall();
        }}
      >
        {item.state.kind === "otherCommand" ? t("mcpPage.config.update") : t("mcpPage.config.install")}
      </button>
    </div>
  );
}

function ClientStateChip({ state }: { state: McpClientStateItem }) {
  const { t } = useTranslation("shell");
  switch (state.kind) {
    case "noFile":
      return <span className="status-chip status-chip-neutral">{t("mcpPage.config.state.noFile")}</span>;
    case "notSetUp":
      return <span className="status-chip status-chip-neutral">{t("mcpPage.config.state.notSetUp")}</span>;
    case "setUp":
      return <span className="status-chip status-chip-success">{t("mcpPage.config.state.setUp")}</span>;
    case "otherCommand":
      return <span className="status-chip status-chip-warning">{t("mcpPage.config.state.otherCommand")}</span>;
    case "unreadable":
      return <span className="status-chip status-chip-warning">{t("mcpPage.config.state.unreadable")}</span>;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The chosen client's configuration, to add by hand. */
function Manual({ item, name }: { item: McpClientItem; name: string }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const how = (): string => {
    switch (item.client) {
      case "claudeCode":
      case "claudeDesktop":
        return t("mcpPage.config.manualJson", { file: item.file });
      case "codex":
        return t("mcpPage.config.manualToml", { file: item.file });
      default: {
        const unknown: never = item.client;
        return unknown;
      }
    }
  };
  return (
    <PagePanel as="aside" title={t("mcpPage.config.manualFor", { client: name })} titleId={`${id}-manual`} className="mcp-manual">
      <div className="page-panel-body">
        <p className="muted">{how()}</p>
        <div className="mcp-code">
          <pre aria-label={t("mcpPage.config.configuration", { client: name })}>{item.manual}</pre>
          <CopyButton text={item.manual} label={t("mcpPage.config.copyConfiguration")} />
        </div>
        {item.addCommand !== null && (
          <>
            <p className="muted">{t("mcpPage.config.orCommand")}</p>
            <div className="mcp-code">
              <pre aria-label={t("mcpPage.config.addCommand")}>{item.addCommand}</pre>
              <CopyButton text={item.addCommand} label={t("mcpPage.config.copyCommand")} />
            </div>
          </>
        )}
        <p className="muted">{t("agents.approvalHelp")}</p>
      </div>
    </PagePanel>
  );
}

/** The change to a client's file, to read before it is written: Cancel writes nothing. */
function ChangeDialog({
  change,
  name,
  onClose,
  onWritten,
}: {
  change: McpClientChangeItem;
  name: string;
  onClose: () => void;
  onWritten: (backup: string | null) => void;
}) {
  const { t } = useTranslation("shell");
  const [writing, setWriting] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const write = async () => {
    setWriting(true);
    setFailure(null);
    const result = await commands.setUpMcpClient(change.client, change.fingerprint);
    if (result.status === "ok") onWritten(result.data);
    else {
      setFailure(errorText(t, "setUpClient", result.error));
      setWriting(false);
    }
  };
  return (
    <Dialog
      title={t("mcpPage.install.title", { client: name })}
      size="lg"
      onCancel={() => {
        if (!writing) onClose();
      }}
    >
      <div className="mcp-install">
        <p className="dialog-text">
          {change.creates ? t("mcpPage.install.creates") : t("mcpPage.install.changes")} <code className="input-code">{change.file}</code>
        </p>
        {!change.creates && (
          <p className="dialog-note">
            {t("mcpPage.install.backup")} {t("mcpPage.install.hidden")}
          </p>
        )}
        <pre className="mcp-diff" aria-label={t("mcpPage.install.diff")} tabIndex={0}>
          {change.lines.map((line, index) => (
            <DiffLine key={index} line={line} />
          ))}
        </pre>
        <p className="dialog-note">{t("mcpPage.install.restart", { client: name })}</p>
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
      </div>
      <div className="dialog-actions">
        <button type="button" className="button" disabled={writing} data-autofocus onClick={onClose}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-primary" disabled={writing || failure !== null} onClick={() => void write()}>
          {t("mcpPage.install.write")}
        </button>
      </div>
    </Dialog>
  );
}

/** A line with its sign, so what changes is not told by color alone. */
function DiffLine({ line }: { line: McpChangeLineItem }) {
  const { t } = useTranslation("shell");
  switch (line.kind) {
    case "same":
      return <span>{`  ${line.text}\n`}</span>;
    case "added":
      return <span className="mcp-diff-added">{`+ ${line.text}\n`}</span>;
    case "removed":
      return <span className="mcp-diff-removed">{`- ${line.text}\n`}</span>;
    case "gap":
      return (
        <span className="mcp-diff-gap">
          {t("mcpPage.install.gap")}
          {"\n"}
        </span>
      );
    default: {
      const unknown: never = line;
      return unknown;
    }
  }
}

function CopyButton({ text, label }: { text: string; label: string }) {
  const { t } = useTranslation("shell");
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="button"
      aria-label={label}
      onClick={() =>
        void navigator.clipboard.writeText(text).then(
          () => setCopied(true),
          () => setCopied(false),
        )
      }
    >
      {copied ? t("agents.copied") : t("agents.copy")}
    </button>
  );
}
