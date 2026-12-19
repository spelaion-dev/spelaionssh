import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AgentServersItem, AuditEntryItem, AuditOutcomeItem, AuditToolItem, WaitingProposalItem } from "../bindings";
import { commands } from "../bindings";
import { folderName, type ServerRef, serverKey } from "../agents";
import {
  type ActivityFilter,
  type AuditPage,
  auditFilter,
  NO_FILTER,
  nextCursor,
  OUTCOMES,
  openToAgents,
  pageOf,
  relativeTime,
  TOOLS,
  whereOfCluster,
  whereOfServer,
  withPage,
} from "../agentActivity";
import { errorText } from "../errorText";
import { shownKeys } from "../keymap";
import { Icon } from "./Icons";
import { ProposalReviewDialog } from "./ProposalReview";

/** What the view knows of the servers, cluster entries and latest call: read when it opens and
 *  on Refresh. */
type Overview =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly listing: AgentServersItem; readonly latest: AuditEntryItem | null }
  | { readonly kind: "failed"; readonly message: string };

/** The calls shown: none yet, or the pages loaded so far. */
type Calls = { readonly kind: "loading" } | { readonly kind: "loaded"; readonly page: AuditPage };

/** How long the search waits after the last key before it asks the core. */
const SEARCH_WAIT_MS = 200;

/** The MCP agents view of the side panel (SSH-261, MCP-5): what agents did, as `spelaionssh
 *  mcp` recorded it in the audit. A status line (how many servers and cluster entries agents
 *  may use, and when the last call was), then the calls, newest first, as compact rows that open
 *  in place; filtered and searched by the core, 200 at a time with "Load more". It reads the
 *  audit when it opens and on Refresh only: nothing polls or watches the file. What agents may
 *  do is turned on in Settings → MCP agents, which its header opens. Above the calls, the
 *  agents' proposals of connections waiting for the person (SSH-276, ADR-035 §6): the client as
 *  it named itself, when, how many; one opens its review. */
export function AgentsPanel({
  proposals,
  onHide,
  onSettings,
}: {
  proposals: readonly WaitingProposalItem[];
  onHide: () => void;
  onSettings: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const id = useId();
  const [overview, setOverview] = useState<Overview>({ kind: "loading" });
  const [filter, setFilter] = useState<ActivityFilter>(NO_FILTER);
  const [search, setSearch] = useState("");
  const [calls, setCalls] = useState<Calls>({ kind: "loading" });
  const [loadingMore, setLoadingMore] = useState(false);
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const [failure, setFailure] = useState<string | null>(null);
  const [refreshed, setRefreshed] = useState(0);
  const [reviewing, setReviewing] = useState<number | null>(null);
  // Only the latest question's answer is shown: an older one, answered late, is dropped.
  const asked = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => setFilter((current) => (current.search === search ? current : { ...current, search })), SEARCH_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, [search]);

  // When the view opens and on Refresh: the servers, cluster entries and latest call.
  useEffect(() => {
    let gone = false;
    void (async () => {
      const [servers, latest] = await Promise.all([commands.agentServers(), commands.agentAudit({ limit: 1 })]);
      if (gone) return;
      if (servers.status === "error") setOverview({ kind: "failed", message: errorText(t, "readAgents", servers.error) });
      else if (latest.status === "error") setOverview({ kind: "failed", message: errorText(t, "readAudit", latest.error) });
      else setOverview({ kind: "loaded", listing: servers.data, latest: latest.data[0] ?? null });
    })();
    return () => {
      gone = true;
    };
  }, [t, refreshed]);

  const listing = overview.kind === "loaded" ? overview.listing : null;

  // The first page, again whenever a filter changes, the view opens or Refresh is pressed.
  useEffect(() => {
    if (listing === null) return;
    const question = ++asked.current;
    setCalls({ kind: "loading" });
    setOpen(new Set());
    void commands.agentAudit(auditFilter(filter, listing, null)).then((result) => {
      if (question !== asked.current) return;
      if (result.status === "ok") {
        setCalls({ kind: "loaded", page: pageOf(result.data) });
        setFailure(null);
      } else {
        setCalls({ kind: "loaded", page: { entries: [], more: false } });
        setFailure(errorText(t, "readAudit", result.error));
      }
    });
  }, [listing, filter, t]);

  const loadMore = useCallback(async () => {
    if (listing === null || calls.kind !== "loaded") return;
    const question = ++asked.current;
    setLoadingMore(true);
    const result = await commands.agentAudit(auditFilter(filter, listing, nextCursor(calls.page.entries)));
    setLoadingMore(false);
    if (question !== asked.current) return;
    if (result.status === "ok") {
      const next = pageOf(result.data);
      setCalls({ kind: "loaded", page: { entries: withPage(calls.page.entries, next.entries), more: next.more } });
      setFailure(null);
    } else setFailure(errorText(t, "readAudit", result.error));
  }, [listing, calls, filter, t]);

  const toolName = (which: AuditToolItem): string => {
    switch (which) {
      case "listConnections":
        return t("agents.toolListConnections");
      case "runCommand":
        return t("agents.toolRunCommand");
      case "listDirectory":
        return t("agents.toolListDirectory");
      case "readFile":
        return t("agents.toolReadFile");
      case "writeFile":
        return t("agents.toolWriteFile");
      case "listContainers":
        return t("agents.toolListContainers");
      case "listPods":
        return t("agents.toolListPods");
      case "proposeConnections":
        return t("agents.toolProposeConnections");
      case "answerProposal":
        return t("agents.toolAnswerProposal");
      case "openShell":
        return t("agents.toolOpenShell");
      case "sendInput":
        return t("agents.toolSendInput");
      case "readScreen":
        return t("agents.toolReadScreen");
      case "closeShell":
        return t("agents.toolCloseShell");
      case "approveInApp":
        return t("agents.toolApproveInApp");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  const outcomeName = (which: AuditOutcomeItem): string => {
    switch (which) {
      case "done":
        return t("agents.outcomeDone");
      case "failed":
        return t("agents.outcomeFailed");
      case "refused":
        return t("agents.outcomeRefused");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  const outcomeTone = (which: AuditOutcomeItem): string => {
    switch (which) {
      case "done":
        return "badge tone-green";
      case "failed":
        return "badge tone-amber";
      case "refused":
        return "badge tone-red";
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  const serverName = (server: ServerRef) =>
    server.folder == null ? server.id : t("agents.teamServer", { id: server.id, folder: folderName(server.folder) });
  const clusterName = (cluster: ServerRef) =>
    cluster.folder == null
      ? t("agents.clusterNamed", { id: cluster.id })
      : t("agents.teamServer", { id: t("agents.clusterNamed", { id: cluster.id }), folder: folderName(cluster.folder) });
  /** Where a call ran: its server or cluster entry, and the container or pod. */
  const whereOf = (entry: AuditEntryItem): string =>
    [
      entry.connection != null ? serverName(entry.connection) : null,
      entry.cluster != null ? clusterName(entry.cluster) : null,
      entry.inside ?? null,
    ]
      .filter((part): part is string => part !== null)
      .join(" · ");
  const exact = new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" });
  const now = Date.now();
  const hide = t("sidePanel.hide");
  const filtered = filter.search.trim() !== "" || filter.tool !== "" || filter.outcome !== "" || filter.where !== "";

  const status = () => {
    switch (overview.kind) {
      case "loading":
        return <p className="agents-view-note">{t("agentsView.loading")}</p>;
      case "failed":
        return (
          <p className="transfers-problem" role="alert">
            <Icon name="error" />
            <span>{overview.message}</span>
          </p>
        );
      case "loaded": {
        const counted = openToAgents(overview.listing);
        return (
          <p className="agents-view-status">
            <span>{t("agentsView.open", { servers: counted.servers, clusters: counted.clusters })}</span>
            {overview.latest === null ? (
              <span>{t("agentsView.noCallsYet")}</span>
            ) : (
              <span title={exact.format(new Date((overview.latest.atMs ?? 0)))}>
                {t("agentsView.lastCall", { when: relativeTime((overview.latest.atMs ?? 0), now, i18n.language) })}
              </span>
            )}
          </p>
        );
      }
      default: {
        const unknown: never = overview;
        return unknown;
      }
    }
  };

  const list = () => {
    if (listing === null) return null;
    if (calls.kind === "loading") return <p className="agents-view-note">{t("agentsView.reading")}</p>;
    const { entries, more } = calls.page;
    if (entries.length === 0) return <p className="agents-view-note">{filtered ? t("agents.noCalls") : t("agentsView.empty")}</p>;
    return (
      <>
        <ul className="agents-view-list" aria-label={t("agentsView.calls")}>
          {entries.map((entry) => {
            const shown = open.has(entry.sequence);
            const detail = `${id}-call-${entry.sequence}`;
            return (
              <li key={entry.sequence} className="agents-view-row">
                <button
                  type="button"
                  className="agents-view-call"
                  aria-expanded={shown}
                  aria-controls={detail}
                  onClick={() =>
                    setOpen((current) => {
                      const next = new Set(current);
                      if (next.has(entry.sequence)) next.delete(entry.sequence);
                      else next.add(entry.sequence);
                      return next;
                    })
                  }
                >
                  <span className="agents-view-tool">{toolName(entry.tool)}</span>
                  <span className="agents-view-time" title={exact.format(new Date((entry.atMs ?? 0)))}>
                    {relativeTime((entry.atMs ?? 0), now, i18n.language)}
                  </span>
                  <span className="agents-view-where">{whereOf(entry)}</span>
                  <span className={outcomeTone(entry.outcome)}>{outcomeName(entry.outcome)}</span>
                </button>
                {shown && (
                  <div id={detail} className="agents-view-detail">
                    {entry.request !== "" && <span className="host-key">{entry.request}</span>}
                    <span>{t("agentsView.client", { client: entry.client })}</span>
                    {entry.message !== "" && <span>{t("agentsView.message", { outcome: outcomeName(entry.outcome), message: entry.message })}</span>}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
        {more && (
          <button type="button" className="button agents-view-more" disabled={loadingMore} onClick={() => void loadMore()}>
            {t("agentsView.loadMore")}
          </button>
        )}
      </>
    );
  };

  return (
    <aside id="agents-panel" className="sidebar" aria-labelledby={`${id}-title`}>
      <div className="sidebar-header">
        <h2 id={`${id}-title`} className="sidebar-title">
          {t("views.agents")}
        </h2>
        <button
          type="button"
          className="icon-button"
          aria-label={t("agents.refresh")}
          title={t("agents.refresh")}
          onClick={() => setRefreshed((n) => n + 1)}
        >
          <Icon name="refresh" />
        </button>
        <button type="button" className="icon-button" aria-label={t("agentsView.settings")} title={t("agentsView.settings")} onClick={onSettings}>
          <Icon name="settings" />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label={hide}
          title={shownKeys("toggle_side_panel") === "" ? hide : t("withShortcut", { label: hide, shortcut: shownKeys("toggle_side_panel") })}
          onClick={onHide}
        >
          <Icon name="hideSidePanel" />
        </button>
      </div>
      {proposals.length > 0 && (
        <section className="agents-proposals" aria-labelledby={`${id}-proposals`}>
          <h3 id={`${id}-proposals`} className="at-hand-heading">
            {t("agentsView.proposals")}
          </h3>
          <ul className="agents-view-list">
            {proposals.map((proposal) => (
              <li key={proposal.id} className="agents-proposal">
                <button
                  type="button"
                  className="agents-view-call"
                  aria-haspopup="dialog"
                  aria-label={t("agentsView.reviewProposal", { client: proposal.client, count: String(proposal.connections) })}
                  onClick={() => setReviewing(proposal.id)}
                >
                  <span className="agents-view-tool">{proposal.client}</span>
                  <span className="agents-view-time" title={exact.format(new Date(proposal.receivedAtMs ?? 0))}>
                    {relativeTime(proposal.receivedAtMs ?? 0, now, i18n.language)}
                  </span>
                  <span className="agents-view-where">{t("agentsView.proposedCount", { count: String(proposal.connections) })}</span>
                  <span className="badge tone-amber">{t("agentsView.toReview")}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      {reviewing !== null && <ProposalReviewDialog id={reviewing} onClose={() => setReviewing(null)} />}
      {status()}
      <div className="agents-view">
        <div className="agents-view-filters">
          <input
            className="input"
            type="search"
            aria-label={t("agentsView.search")}
            placeholder={t("agentsView.search")}
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
          <select
            className="input"
            aria-label={t("agents.filterTool")}
            value={filter.tool}
            onChange={(event) => {
              const tool = TOOLS.find((which) => which === event.target.value) ?? "";
              setFilter((current) => ({ ...current, tool }));
            }}
          >
            <option value="">{t("agents.allTools")}</option>
            {TOOLS.map((which) => (
              <option key={which} value={which}>
                {toolName(which)}
              </option>
            ))}
          </select>
          <select
            className="input"
            aria-label={t("agents.filterOutcome")}
            value={filter.outcome}
            onChange={(event) => {
              const outcome = OUTCOMES.find((which) => which === event.target.value) ?? "";
              setFilter((current) => ({ ...current, outcome }));
            }}
          >
            <option value="">{t("agents.allOutcomes")}</option>
            {OUTCOMES.map((which) => (
              <option key={which} value={which}>
                {outcomeName(which)}
              </option>
            ))}
          </select>
          <select
            className="input"
            aria-label={t("agents.filterServer")}
            value={filter.where}
            onChange={(event) => {
              const where = event.target.value;
              setFilter((current) => ({ ...current, where }));
            }}
          >
            <option value="">{t("agents.allServers")}</option>
            {(listing?.servers ?? []).map((each) => (
              <option key={serverKey(each)} value={whereOfServer(each)}>
                {serverName(each)}
              </option>
            ))}
            {(listing?.clusters ?? []).map((each) => (
              <option key={`cluster-${serverKey(each)}`} value={whereOfCluster(each)}>
                {clusterName(each)}
              </option>
            ))}
          </select>
        </div>
        {failure !== null && (
          <p className="transfers-problem" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        {list()}
      </div>
    </aside>
  );
}
