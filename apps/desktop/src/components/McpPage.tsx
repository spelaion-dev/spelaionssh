import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuditEntryItem, WaitingProposalItem } from "../bindings";
import { commands } from "../bindings";
import { showWholeField } from "../wholeField";
import { McpActivity } from "./McpActivity";
import { McpConfiguration } from "./McpConfiguration";
import { McpSecurity } from "./McpSecurity";
import { PageHeader } from "./FullPage";
import { Segmented } from "./Segmented";

/** The page's sections, as SpelaionDB's MCP page has them. */
export type McpSection = "configuration" | "activity" | "security";
const SECTIONS: readonly McpSection[] = ["configuration", "activity", "security"];

/** What this computer proves about the server: the last call recorded; with none, how many AI
 *  clients start it. Never that it runs, which the app cannot know, since each AI client starts
 *  its own `spelaionssh mcp`. */
type ServerState =
  | { readonly kind: "unknown" }
  | { readonly kind: "notSetUp" }
  | { readonly kind: "setUp"; readonly clients: number }
  | { readonly kind: "called"; readonly latest: AuditEntryItem };

/** The MCP agents page (SSH-261 and SSH-64 brought together), opened by the activity bar's MCP
 *  agents in place of the side panel and the workspace, laid out as SpelaionDB's MCP page (its
 *  ADR-033 and ADR-100 point 5): a header with the page's state (the last call recorded, or the
 *  clients set up), then Configuration (setting SpelaionSSH's server up in an AI client), Activity (what waits for the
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
  // Read when the page opens, when its section changes, after a client is set up and after the
  // record of calls is cleared, as
  // SpelaionDB's page reads its own. Only the latest question's answer is shown.
  const asked = useRef(0);
  const readState = useCallback(() => {
    const mine = ++asked.current;
    void serverState().then((next) => {
      if (mine === asked.current) setState(next);
    });
  }, []);
  useEffect(() => {
    readState();
    return () => {
      asked.current += 1;
    };
  }, [readState, section]);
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
    <section id="agents-panel" className="full-page mcp-page" onFocus={showWholeField} aria-labelledby={`${id}-title`}>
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
              return <McpConfiguration onSetUp={readState} />;
            case "activity":
              return <McpActivity proposals={proposals} onCleared={readState} />;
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

async function serverState(): Promise<ServerState> {
  // The record of a clearing is not a call (ADR-038).
  const audit = await commands.agentAudit({ callsOnly: true, limit: 1 });
  if (audit.status !== "ok") return { kind: "unknown" };
  const latest = audit.data.entries[0];
  if (latest !== undefined) return { kind: "called", latest };
  const listed = await commands.mcpClients();
  if (listed.status !== "ok") return { kind: "unknown" };
  const clients = listed.data.clients.filter(({ state }) => state.kind === "setUp" || state.kind === "otherCommand").length;
  return clients === 0 ? { kind: "notSetUp" } : { kind: "setUp", clients };
}

/** The page's state as a chip with its dot: a ring when nothing is set up, filled otherwise, so
 *  the state is not told by color alone. */
function ServerStateChip({ state }: { state: ServerState }) {
  const { t, i18n } = useTranslation("shell");
  const dates = useMemo(() => new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "short" }), [i18n.language]);
  switch (state.kind) {
    case "unknown":
      return null;
    case "notSetUp":
      return (
        <span className="status-chip status-chip-dot status-chip-neutral mcp-server-state" title={t("mcpPage.state.notSetUpHint")}>
          {t("mcpPage.state.notSetUp")}
        </span>
      );
    case "setUp":
      return (
        <span
          className="status-chip status-chip-dot status-chip-success status-chip-dot-filled mcp-server-state"
          title={t("mcpPage.state.setUpHint")}
        >
          {state.clients === 1 ? t("mcpPage.state.setUpOne") : t("mcpPage.state.setUpMany", { count: String(state.clients) })}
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
