import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AgentServersItem, ApprovalAnswerItem, AuditEntryItem, AuditOutcomeItem, AuditToolItem, WaitingProposalItem } from "../bindings";
import { commands } from "../bindings";
import { folderName, type ServerRef, serverKey } from "../agents";
import {
  type ActivityFilter,
  type AuditPage,
  auditFilter,
  NO_FILTER,
  nextCursor,
  OUTCOMES,
  pageOf,
  relativeTime,
  TOOLS,
  whereOfCluster,
  whereOfServer,
  withPage,
} from "../agentActivity";
import { errorText } from "../errorText";
import { ApprovalBody, approvalServer, approvalTitle, useWaitingApprovals } from "./Approvals";
import { PageBanner, PagePanel } from "./FullPage";
import { ProposalReviewDialog } from "./ProposalReview";

/** The servers and cluster entries, for the filter: none yet, read, or why not. */
type Listing =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly listing: AgentServersItem }
  | { readonly kind: "failed"; readonly message: string };

/** The calls shown: none yet, or the pages loaded so far. */
type Calls = { readonly kind: "loading" } | { readonly kind: "loaded"; readonly page: AuditPage };

/** How long the search waits after the last key before it asks the core. */
const SEARCH_WAIT_MS = 200;

/** The MCP agents page's Activity (SSH-261, SSH-276, SSH-217, MCP-5), laid out as SpelaionDB's
 *  MCP page's: the agents' calls waiting for the person's approval and their proposals of
 *  connections waiting for review, at the top while any wait; then what agents did, as
 *  `spelaionssh mcp` recorded it in the audit: a table, newest first, filtered and searched by
 *  the core, 200 at a time with "Load more". It reads the audit when it opens and on Refresh
 *  only: nothing polls or watches the file. Approving, refusing and reviewing go to the core,
 *  which decides what an answer does. */
export function McpActivity({ proposals }: { proposals: readonly WaitingProposalItem[] }) {
  return (
    <div className="mcp-activity-tab">
      <WaitingApprovals />
      <WaitingProposals proposals={proposals} />
      <RecordedCalls />
    </div>
  );
}

/** Agents' calls waiting for the person's approval (ADR-034), from the core's own list: the
 *  same Approve and Refuse as the cards. Nothing is drawn while none waits. */
function WaitingApprovals() {
  const { t } = useTranslation("shell");
  const id = useId();
  const [waiting, setWaiting] = useWaitingApprovals();
  if (waiting.length === 0) return null;
  const answer = (request: string, given: ApprovalAnswerItem) => {
    // The list is read again when the core says the question ended, answered or not.
    setWaiting((current) => current.filter((each) => each.id !== request));
    void commands.answerApproval(request, given);
  };
  return (
    <PagePanel title={t("mcpPage.activity.approvalsTitle", { count: String(waiting.length) })} titleId={`${id}-approvals`} className="mcp-pending">
      <ul className="page-list mcp-pending-list" aria-labelledby={`${id}-approvals`}>
        {waiting.map((request) => {
          const title = approvalTitle(t, request.call, approvalServer(t, request));
          return (
            <li key={request.id} className="mcp-pending-row" data-approval={request.id} aria-label={title}>
              <div className="mcp-pending-text">
                <div className="mcp-pending-head">
                  <strong>{title}</strong>
                  <span className="muted">{t("approvals.client", { client: request.client })}</span>
                </div>
                <ApprovalBody call={request.call} />
                <p className="muted mcp-pending-note">{t("approvals.note")}</p>
              </div>
              <div className="mcp-pending-actions">
                <button type="button" className="button" onClick={() => answer(request.id, "refuse")}>
                  {t("approvals.refuse")}
                </button>
                <button type="button" className="button" onClick={() => answer(request.id, "approve")}>
                  {t("approvals.approve")}
                </button>
              </div>
            </li>
          );
        })}
      </ul>
    </PagePanel>
  );
}

/** The agents' proposals of connections waiting for the person (SSH-276, ADR-035 §6): the
 *  client as it named itself, when, how many; one opens its review. */
function WaitingProposals({ proposals }: { proposals: readonly WaitingProposalItem[] }) {
  const { t, i18n } = useTranslation("shell");
  const id = useId();
  const [reviewing, setReviewing] = useState<number | null>(null);
  const exact = new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" });
  const now = Date.now();
  return (
    <>
      {proposals.length > 0 && (
        <PagePanel title={t("mcpPage.activity.proposalsTitle", { count: String(proposals.length) })} titleId={`${id}-proposals`} className="mcp-pending">
          <ul className="page-list mcp-pending-list agents-proposals" aria-labelledby={`${id}-proposals`}>
            {proposals.map((proposal) => (
              <li key={proposal.id} className="mcp-pending-row agents-proposal">
                <div className="mcp-pending-text">
                  <div className="mcp-pending-head">
                    <strong>{proposal.client}</strong>
                    <span className="muted" title={exact.format(new Date(proposal.receivedAtMs ?? 0))}>
                      {relativeTime(proposal.receivedAtMs ?? 0, now, i18n.language)}
                    </span>
                    <span className="muted">{t("agentsView.proposedCount", { count: String(proposal.connections) })}</span>
                  </div>
                </div>
                <div className="mcp-pending-actions">
                  <button
                    type="button"
                    className="button"
                    aria-haspopup="dialog"
                    aria-label={t("agentsView.reviewProposal", { client: proposal.client, count: String(proposal.connections) })}
                    onClick={() => setReviewing(proposal.id)}
                  >
                    {t("mcpPage.activity.review")}
                  </button>
                </div>
              </li>
            ))}
          </ul>
        </PagePanel>
      )}
      {reviewing !== null && <ProposalReviewDialog id={reviewing} onClose={() => setReviewing(null)} />}
    </>
  );
}

/** What agents did, as the audit recorded it. */
function RecordedCalls() {
  const { t, i18n } = useTranslation("shell");
  const id = useId();
  const [listed, setListed] = useState<Listing>({ kind: "loading" });
  const [filter, setFilter] = useState<ActivityFilter>(NO_FILTER);
  const [search, setSearch] = useState("");
  const [calls, setCalls] = useState<Calls>({ kind: "loading" });
  const [loadingMore, setLoadingMore] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [refreshed, setRefreshed] = useState(0);
  // Only the latest question's answer is shown: an older one, answered late, is dropped.
  const asked = useRef(0);
  const exact = useMemo(() => new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" }), [i18n.language]);

  useEffect(() => {
    const timer = window.setTimeout(() => setFilter((current) => (current.search === search ? current : { ...current, search })), SEARCH_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, [search]);

  // When the tab opens and on Refresh: the servers and cluster entries, for the filter.
  useEffect(() => {
    let gone = false;
    void commands.agentServers().then((result) => {
      if (gone) return;
      if (result.status === "ok") setListed({ kind: "loaded", listing: result.data });
      else setListed({ kind: "failed", message: errorText(t, "readAgents", result.error) });
    });
    return () => {
      gone = true;
    };
  }, [t, refreshed]);

  const listing = listed.kind === "loaded" ? listed.listing : null;

  // The first page, again whenever a filter changes, the tab opens or Refresh is pressed.
  useEffect(() => {
    if (listing === null) return;
    const question = ++asked.current;
    setCalls({ kind: "loading" });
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
      case "unknownTool":
        return t("agents.toolUnknownTool");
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
  /** The server or cluster entry a call was about, when it was about one. */
  const aboutOf = (entry: AuditEntryItem): ServerRef | null => entry.connection ?? entry.cluster ?? null;
  const filtered = filter.search.trim() !== "" || filter.tool !== "" || filter.outcome !== "" || filter.where !== "";

  const table = () => {
    if (listed.kind === "failed") return null;
    if (listing === null || calls.kind === "loading") return <p className="muted">{t("agentsView.reading")}</p>;
    const { entries, more } = calls.page;
    if (entries.length === 0) {
      return (
        <div className="mcp-empty">
          <p>{filtered ? t("agents.noCalls") : t("mcpPage.activity.empty")}</p>
        </div>
      );
    }
    return (
      <>
        <table className="mcp-events-table" aria-label={t("agentsView.calls")}>
          <thead>
            <tr>
              <th scope="col">{t("mcpPage.activity.time")}</th>
              <th scope="col">{t("mcpPage.activity.folder")}</th>
              <th scope="col">{t("mcpPage.activity.server")}</th>
              <th scope="col">{t("mcpPage.activity.inside")}</th>
              <th scope="col">{t("agents.filterTool")}</th>
              <th scope="col">{t("mcpPage.activity.request")}</th>
              <th scope="col">{t("agents.filterOutcome")}</th>
              <th scope="col">{t("mcpPage.activity.client")}</th>
            </tr>
          </thead>
          <tbody>
            {entries.map((entry) => {
              const about = aboutOf(entry);
              return (
                <tr key={entry.sequence} className="mcp-call" data-sequence={entry.sequence}>
                  <td className="nowrap" title={relativeTime(entry.atMs ?? 0, Date.now(), i18n.language)}>
                    {exact.format(new Date(entry.atMs ?? 0))}
                  </td>
                  <td title={about?.folder ?? undefined}>
                    {about === null ? (
                      <span className="muted">—</span>
                    ) : about.folder == null ? (
                      <span className="muted">{t("mcpPage.activity.personal")}</span>
                    ) : (
                      folderName(about.folder)
                    )}
                  </td>
                  <td>
                    {entry.connection != null
                      ? entry.connection.id
                      : entry.cluster != null
                        ? t("agents.clusterNamed", { id: entry.cluster.id })
                        : <span className="muted">—</span>}
                  </td>
                  <td>{entry.inside ?? <span className="muted">—</span>}</td>
                  <td className="nowrap">{toolName(entry.tool)}</td>
                  <td>
                    {entry.request !== "" && <code className="mcp-statement">{entry.request}</code>}
                    {entry.message !== "" && <div className="muted mcp-detail">{entry.message}</div>}
                  </td>
                  <td className="nowrap">
                    <span className={outcomeTone(entry.outcome)}>{outcomeName(entry.outcome)}</span>
                  </td>
                  <td>{entry.client}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {more && (
          <button type="button" className="button mcp-more" disabled={loadingMore} onClick={() => void loadMore()}>
            {t("agentsView.loadMore")}
          </button>
        )}
      </>
    );
  };

  const count = calls.kind === "loaded" ? calls.page.entries.length : 0;
  return (
    <PagePanel title={t("mcpPage.activity.title")} titleId={`${id}-calls`} className="mcp-activity">
      <div className="page-panel-body">
        <div className="mcp-activity-bar">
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
          <button type="button" className="button" onClick={() => setRefreshed((n) => n + 1)}>
            {t("agents.refresh")}
          </button>
          <span className="muted mcp-count" role="status" aria-live="polite">
            {calls.kind === "loading"
              ? t("agentsView.reading")
              : calls.page.more
                ? t("mcpPage.activity.countMore", { count: String(count) })
                : t("mcpPage.activity.count", { count: String(count) })}
          </span>
        </div>
        {listed.kind === "failed" && (
          <PageBanner tone="danger" role="alert">
            {listed.message}
          </PageBanner>
        )}
        {failure !== null && (
          <PageBanner tone="danger" role="alert">
            {failure}
          </PageBanner>
        )}
        {table()}
      </div>
    </PagePanel>
  );
}
