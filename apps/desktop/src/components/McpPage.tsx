import { useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuditEntryItem, McpSetupItem, WaitingProposalItem } from "../bindings";
import { commands } from "../bindings";
import { type Client, CLIENTS, snippet } from "../agents";
import { McpActivity } from "./McpActivity";
import { McpSecurity } from "./McpSecurity";
import { PageBanner, PageHeader, PagePanel } from "./FullPage";
import { Segmented } from "./Segmented";

/** The page's sections, as SpelaionDB's MCP page has them. */
export type McpSection = "configuration" | "activity" | "security";
const SECTIONS: readonly McpSection[] = ["configuration", "activity", "security"];

/** What the audit proves about the server: the last call recorded, or none. Never that it runs,
 *  which the app cannot know, since each AI client starts its own `spelaionssh mcp`. */
type ServerState =
  | { readonly kind: "unknown" }
  | { readonly kind: "noCalls" }
  | { readonly kind: "called"; readonly latest: AuditEntryItem };

/** The MCP agents page (SSH-261 and SSH-64 brought together), opened by the activity bar's MCP
 *  agents in place of the side panel and the workspace, laid out as SpelaionDB's MCP page (its
 *  ADR-033 and ADR-100 point 5): a header with the page's state (the last call recorded), then
 *  Configuration (how to add SpelaionSSH's server to an AI client), Activity (what waits for the
 *  person and what agents did) and Security (what agents may do on each server and cluster). A
 *  thin adapter: the core decides every permission; this page only shows them and asks. */
export function McpPage({
  proposals,
  section,
  onSection,
}: {
  proposals: readonly WaitingProposalItem[];
  section: McpSection;
  onSection: (section: McpSection) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [state, setState] = useState<ServerState>({ kind: "unknown" });
  // Read when the page opens and when its section changes, as SpelaionDB's page reads its own.
  useEffect(() => {
    let gone = false;
    void commands.agentAudit({ limit: 1 }).then((result) => {
      if (gone) return;
      if (result.status === "ok") {
        const latest = result.data[0];
        setState(latest === undefined ? { kind: "noCalls" } : { kind: "called", latest });
      } else setState({ kind: "unknown" });
    });
    return () => {
      gone = true;
    };
  }, [section]);
  const sectionName = (which: McpSection): string => {
    switch (which) {
      case "configuration":
        return t("mcpPage.tabs.configuration");
      case "activity":
        return t("mcpPage.tabs.activity");
      case "security":
        return t("mcpPage.tabs.security");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  return (
    <section id="agents-panel" className="full-page mcp-page" aria-labelledby={`${id}-title`}>
      <PageHeader titleId={`${id}-title`} title={t("mcpPage.title")} description={t("mcpPage.intro")} state={<ServerStateChip state={state} />} />
      <Segmented<McpSection>
        className="page-sections"
        label={t("mcpPage.sections")}
        value={section}
        options={SECTIONS.map((which) => [which, sectionName(which)] as const)}
        onChange={onSection}
      />
      <div className="mcp-section" role="region" aria-label={sectionName(section)}>
        {(() => {
          switch (section) {
            case "configuration":
              return <Configuration />;
            case "activity":
              return <McpActivity proposals={proposals} />;
            case "security":
              return <McpSecurity />;
            default: {
              const unknown: never = section;
              return unknown;
            }
          }
        })()}
      </div>
    </section>
  );
}

/** The page's state as a chip with its dot: a ring when no call is recorded, filled once one
 *  is, so the state is not told by color alone. */
function ServerStateChip({ state }: { state: ServerState }) {
  const { t, i18n } = useTranslation("shell");
  const dates = useMemo(() => new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "short" }), [i18n.language]);
  switch (state.kind) {
    case "unknown":
      return null;
    case "noCalls":
      return (
        <span className="status-chip status-chip-dot status-chip-neutral mcp-server-state" title={t("mcpPage.state.noCallsHint")}>
          {t("mcpPage.state.noCalls")}
        </span>
      );
    case "called": {
      const time = dates.format(new Date(state.latest.atMs ?? 0));
      return (
        <span
          className="status-chip status-chip-dot status-chip-success status-chip-dot-filled mcp-server-state"
          title={t("mcpPage.state.calledHint", { client: state.latest.client, time })}
        >
          {t("mcpPage.state.called", { time })}
        </span>
      );
    }
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** How to add SpelaionSSH's server to the common AI clients: the clients at the left, the chosen
 *  one's configuration at the right, to copy. The app writes no client's file. */
function Configuration() {
  const { t } = useTranslation("shell");
  const id = useId();
  const [setup, setSetup] = useState<McpSetupItem | null>(null);
  const [client, setClient] = useState<Client>("claudeCode");
  useEffect(() => {
    void commands.mcpSetup().then((result) => {
      if (result.status === "ok") setSetup(result.data);
    });
  }, []);
  const clientName = (which: Client): string => {
    switch (which) {
      case "claudeCode":
        return t("mcpPage.config.claudeCode");
      case "claudeDesktop":
        return t("mcpPage.config.claudeDesktop");
      case "codex":
        return t("mcpPage.config.codex");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  /** Where the client keeps its configuration, as a person finds it. */
  const whereOf = (which: Client): string => {
    switch (which) {
      case "claudeCode":
        return t("mcpPage.config.claudeCodeWhere");
      case "claudeDesktop":
        return t("mcpPage.config.claudeDesktopWhere");
      case "codex":
        return t("mcpPage.config.codexWhere");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  /** What to do with the configuration shown. */
  const howOf = (which: Client): string => {
    switch (which) {
      case "claudeCode":
        return t("mcpPage.config.claudeCodeHow");
      case "claudeDesktop":
        return t("mcpPage.config.claudeDesktopHow");
      case "codex":
        return t("mcpPage.config.codexHow");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  if (setup === null) return null;
  const text = snippet(client, setup);
  return (
    <div className="mcp-configuration">
      {!setup.found && (
        <PageBanner tone="warning" role="status">
          {t("agents.programNotFound")}
        </PageBanner>
      )}
      <div className="mcp-configuration-panels">
        <PagePanel title={t("mcpPage.config.clients")} titleId={`${id}-clients`} className="mcp-clients">
          {setup.found && (
            <p className="muted mcp-cli">
              {t("mcpPage.config.program")} <code>{setup.command}</code>
            </p>
          )}
          <ul className="page-list page-list-select mcp-client-list" aria-labelledby={`${id}-clients`}>
            {CLIENTS.map((which) => (
              <li key={which}>
                <button
                  type="button"
                  className={which === client ? "mcp-client-row selected" : "mcp-client-row"}
                  aria-pressed={which === client}
                  onClick={() => setClient(which)}
                >
                  <span className="mcp-client-name">{clientName(which)}</span>
                  <code className="mcp-client-path">{whereOf(which)}</code>
                </button>
              </li>
            ))}
          </ul>
          <p className="muted page-panel-note">{t("agents.clientsHelp")}</p>
        </PagePanel>
        <PagePanel as="aside" title={t("mcpPage.config.manualFor", { client: clientName(client) })} titleId={`${id}-manual`} className="mcp-manual">
          <div className="page-panel-body">
            <p className="muted">{howOf(client)}</p>
            <div className="mcp-code">
              <pre aria-label={t("mcpPage.config.configuration", { client: clientName(client) })}>{text}</pre>
              <CopyButton key={client} text={text} />
            </div>
            <p className="muted">{t("agents.approvalHelp")}</p>
          </div>
        </PagePanel>
      </div>
    </div>
  );
}

function CopyButton({ text }: { text: string }) {
  const { t } = useTranslation("shell");
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="button"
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
