import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AgentServersItem,
  ApprovalAnswerItem,
  AuditClearableItem,
  AuditClearedItem,
  AuditEntryItem,
  AuditFilterItem_Deserialize,
  AuditFormatItem,
  AuditOutcomeItem,
  AuditSessionItem,
  AuditToolItem,
  WaitingProposalItem,
} from "../bindings";
import { commands } from "../bindings";
import { folderName, type ServerRef, serverKey } from "../agents";
import {
  type ActivityFilter,
  AUDIT_PAGE,
  type AuditPage,
  auditFilter,
  dayText,
  durationText,
  NO_CALLS,
  NO_FILTER,
  nextCursor,
  OUTCOMES,
  pageOf,
  relativeTime,
  type SessionPage,
  sessionsOf,
  TOOLS,
  whereOfCluster,
  whereOfServer,
  withPage,
} from "../agentActivity";
import { errorText } from "../errorText";
import { ApprovalBody, approvalServer, approvalTitle, useWaitingApprovals } from "./Approvals";
import { Dialog } from "./Dialog";
import { PageBanner, PagePanel } from "./FullPage";
import { Icon } from "./Icons";
import { PathField } from "./KeyActions";
import { ProposalReviewDialog } from "./ProposalReview";
import { Segmented } from "./Segmented";

/** The servers and cluster entries, for the filter: none yet, read, or why not. */
type Listing =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly listing: AgentServersItem }
  | { readonly kind: "failed"; readonly message: string };

/** The calls shown: none yet, or the pages loaded so far. */
type Calls = { readonly kind: "loading" } | { readonly kind: "loaded"; readonly page: AuditPage };

/** What the panel shows: the calls, all of them or one session's, or the sessions. */
type View = { readonly kind: "events"; readonly session: AuditSessionItem | null } | { readonly kind: "sessions" };

/** The sessions shown: none yet, those loaded so far, or why not. */
type SessionList =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly page: SessionPage }
  | { readonly kind: "failed"; readonly message: string };

/** How long the search waits after the last key before it asks the core. */
const SEARCH_WAIT_MS = 200;

/** The MCP agents page's Activity (SSH-261, SSH-276, SSH-217, MCP-5), laid out as SpelaionDB's
 *  MCP page's: the agents' calls waiting for the person's approval and their proposals of
 *  connections waiting for review, at the top while any wait; then what agents did, as
 *  `spelaionssh mcp` recorded it in the audit: a table, newest first, filtered and searched by
 *  the core, 200 at a time with "Load more", with how many the filters keep and their export; or,
 *  beside them, the runs of the MCP server they came to (SSH-301). The person may clear the record
 *  whole, which leaves a record of that (SSH-317, ADR-038). It reads the audit when it opens and on Refresh
 *  only: nothing polls or watches the file. Approving, refusing and reviewing go to the core,
 *  which decides what an answer does. */
export function McpActivity({ proposals, onCleared }: { proposals: readonly WaitingProposalItem[]; onCleared: () => void }) {
  return (
    <div className="mcp-activity-tab">
      <WaitingApprovals />
      <WaitingProposals proposals={proposals} />
      <RecordedCalls onCleared={onCleared} />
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

/** What agents did, as the audit recorded it: its calls ("Events"), or the sessions of
 *  `spelaionssh mcp` they came to, one of which opens its calls. */
function RecordedCalls({ onCleared }: { onCleared: () => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [view, setView] = useState<View>({ kind: "events", session: null });
  const content = () => {
    switch (view.kind) {
      case "events":
        return (
          <Events session={view.session} onLeaveSession={() => setView({ kind: "events", session: null })} onCleared={onCleared} />
        );
      case "sessions":
        return <AgentSessions onOpen={(session) => setView({ kind: "events", session })} />;
      default: {
        const unknown: never = view;
        return unknown;
      }
    }
  };
  return (
    <PagePanel
      title={t("mcpPage.activity.title")}
      titleId={`${id}-calls`}
      className="mcp-activity"
      action={
        <Segmented<View["kind"]>
          label={t("mcpPage.activity.views")}
          value={view.kind}
          options={[
            ["events", t("mcpPage.activity.events")],
            ["sessions", t("mcpPage.activity.sessions")],
          ]}
          onChange={(kind) => setView(kind === "events" ? { kind, session: null } : { kind })}
        />
      }
    >
      <div className="page-panel-body">{content()}</div>
    </PagePanel>
  );
}

/** The runs of the MCP server (SSH-301), the one that called last first: its client, when its
 *  first call came and its last one ended, and how many it made. */
function AgentSessions({ onOpen }: { onOpen: (session: AuditSessionItem) => void }) {
  const { t, i18n } = useTranslation("shell");
  const [shown, setShown] = useState(AUDIT_PAGE);
  const [list, setList] = useState<SessionList>({ kind: "loading" });
  const [refreshed, setRefreshed] = useState(0);
  const exact = useMemo(() => new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" }), [i18n.language]);
  const numbers = useMemo(() => new Intl.NumberFormat(i18n.language), [i18n.language]);

  useEffect(() => {
    let gone = false;
    void commands.agentAuditSessions(shown + 1).then((result) => {
      if (gone) return;
      if (result.status === "ok") setList({ kind: "loaded", page: sessionsOf(result.data, shown) });
      else setList({ kind: "failed", message: errorText(t, "readAudit", result.error) });
    });
    return () => {
      gone = true;
    };
  }, [t, shown, refreshed]);

  const table = () => {
    switch (list.kind) {
      case "loading":
        return <p className="muted">{t("agentsView.reading")}</p>;
      case "failed":
        return (
          <PageBanner tone="danger" role="alert">
            {list.message}
          </PageBanner>
        );
      case "loaded":
        break;
      default: {
        const unknown: never = list;
        return unknown;
      }
    }
    if (list.page.sessions.length === 0) {
      return (
        <div className="mcp-empty">
          <p>{t("mcpPage.activity.noSessions")}</p>
        </div>
      );
    }
    return (
      <>
        <table className="mcp-events-table" aria-label={t("mcpPage.activity.sessions")}>
          <thead>
            <tr>
              <th scope="col">{t("mcpPage.activity.client")}</th>
              <th scope="col">{t("mcpPage.activity.start")}</th>
              <th scope="col">{t("mcpPage.activity.lastCall")}</th>
              <th scope="col">{t("mcpPage.activity.calls")}</th>
              <td />
            </tr>
          </thead>
          <tbody>
            {list.page.sessions.map((session) => {
              const start = exact.format(new Date(session.startedMs ?? 0));
              return (
                <tr key={session.session} className="mcp-session" data-session={session.session}>
                  <td title={t("mcpPage.activity.sessionId", { session: session.session })}>{session.client}</td>
                  <td className="nowrap">{start}</td>
                  <td className="nowrap">{exact.format(new Date(session.lastCallMs ?? 0))}</td>
                  <td>
                    {numbers.format(session.calls)}
                    {session.refused > 0 && ` · ${t("mcpPage.activity.refusedCount", { count: numbers.format(session.refused) })}`}
                    {session.failed > 0 && ` · ${t("mcpPage.activity.failedCount", { count: numbers.format(session.failed) })}`}
                  </td>
                  <td className="nowrap">
                    <button
                      type="button"
                      className="button"
                      aria-label={t("mcpPage.activity.showCallsOf", { client: session.client, start })}
                      onClick={() => onOpen(session)}
                    >
                      {t("mcpPage.activity.showCalls")}
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {list.page.more && (
          <button type="button" className="button mcp-more" onClick={() => setShown((count) => count + AUDIT_PAGE)}>
            {t("agentsView.loadMore")}
          </button>
        )}
      </>
    );
  };

  return (
    <>
      <div className="mcp-activity-bar">
        <button type="button" className="button" onClick={() => setRefreshed((n) => n + 1)}>
          {t("agents.refresh")}
        </button>
      </div>
      {table()}
    </>
  );
}

/** Where to write the events the filters keep, and as what (SSH-301). The path is the person's:
 *  typed, or chosen in the system's dialog. */
function ExportEvents({
  format,
  filter,
  onClose,
  onExported,
}: {
  format: AuditFormatItem;
  filter: AuditFilterItem_Deserialize;
  onClose: () => void;
  onExported: (count: number, file: string) => void;
}) {
  const { t } = useTranslation("shell");
  const [path, setPath] = useState(`~/spelaionssh-mcp-activity.${format}`);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const write = async () => {
    setBusy(true);
    setFailure(null);
    const result = await commands.exportAgentAudit(filter, format, path);
    setBusy(false);
    if (result.status === "ok") onExported(result.data.count, result.data.file);
    else setFailure(errorText(t, "exportAudit", result.error));
  };
  return (
    <Dialog
      title={format === "csv" ? t("mcpPage.activity.exportCsvTitle") : t("mcpPage.activity.exportJsonTitle")}
      description={t("mcpPage.activity.exportAbout")}
      size="md"
      onCancel={onClose}
    >
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void write();
        }}
      >
        <PathField label={t("mcpPage.activity.exportFile")} help={t("mcpPage.activity.exportFileHelp")} path={path} save onChange={setPath} autoFocus />
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onClose}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={busy || path.trim() === ""}>
            {t("mcpPage.activity.exportAction")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** "Clear the agents' activity?" (SSH-317, ADR-038): how many calls go and from when to when, as
 *  the core just counted them. Cancel has the focus and Escape is Cancel; the core deletes up to
 *  the last call counted and leaves the record of it. */
function ClearActivity({ clearable, onClose, onCleared }: { clearable: AuditClearableItem; onClose: () => void; onCleared: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const { count, oldestMs, newestMs } = clearable.what;
  const from = dayText(oldestMs ?? 0, i18n.language);
  const to = dayText(newestMs ?? 0, i18n.language);
  const clear = async () => {
    setBusy(true);
    setFailure(null);
    const result = await commands.clearAgentAudit(clearable.upTo);
    setBusy(false);
    if (result.status === "ok") onCleared();
    else setFailure(errorText(t, "clearAudit", result.error));
  };
  return (
    <Dialog title={t("mcpPage.activity.clearTitle")} size="sm" onCancel={onClose}>
      <p className="dialog-text">
        {count === 1
          ? t("mcpPage.activity.clearAboutOne", { from })
          : t("mcpPage.activity.clearAboutMany", { count: new Intl.NumberFormat(i18n.language).format(count), from, to })}
      </p>
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>
            {failure} {t("mcpPage.activity.clearFailed")}
          </span>
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onClose}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-danger" disabled={busy} onClick={() => void clear()}>
          {t("mcpPage.activity.clearAction")}
        </button>
      </div>
    </Dialog>
  );
}

/** The calls, of every session or of the one open, with the filters over them. */
function Events({
  session,
  onLeaveSession,
  onCleared,
}: {
  session: AuditSessionItem | null;
  onLeaveSession: () => void;
  onCleared: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const [listed, setListed] = useState<Listing>({ kind: "loading" });
  const [filter, setFilter] = useState<ActivityFilter>(NO_FILTER);
  const [search, setSearch] = useState("");
  const [calls, setCalls] = useState<Calls>({ kind: "loading" });
  const [loadingMore, setLoadingMore] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [refreshed, setRefreshed] = useState(0);
  const [exporting, setExporting] = useState<AuditFormatItem | null>(null);
  /** What the last export wrote, until something else is asked for. */
  const [exported, setExported] = useState<string | null>(null);
  /** What there is to clear, whatever the filters keep: none when there is nothing. */
  const [clearable, setClearable] = useState<AuditClearableItem | null>(null);
  /** The calls the open dialog asks about. */
  const [clearing, setClearing] = useState<AuditClearableItem | null>(null);
  // Only the latest question's answer is shown: an older one, answered late, is dropped.
  const asked = useRef(0);
  const exact = useMemo(() => new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" }), [i18n.language]);
  const numbers = useMemo(() => new Intl.NumberFormat(i18n.language), [i18n.language]);
  const opened = session?.session ?? null;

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

  // When the tab opens and on Refresh too: whether there is something to clear.
  useEffect(() => {
    let gone = false;
    void commands.agentAuditClearable().then((result) => {
      // The list says why the audit cannot be read.
      if (!gone) setClearable(result.status === "ok" ? result.data : null);
    });
    return () => {
      gone = true;
    };
  }, [refreshed]);

  /** Counts again, for the dialog to say what is there now. */
  const askToClear = async () => {
    const result = await commands.agentAuditClearable();
    if (result.status === "ok") {
      setClearable(result.data);
      setClearing(result.data);
    } else setFailure(errorText(t, "readAudit", result.error));
  };

  /** Everything is read again with no filter, so the record of the clearing shows. */
  const cleared = () => {
    setClearing(null);
    setSearch("");
    setFilter(NO_FILTER);
    setRefreshed((n) => n + 1);
    onLeaveSession();
    onCleared();
  };

  // The first page, again whenever a filter changes, the tab opens or Refresh is pressed.
  useEffect(() => {
    if (listing === null) return;
    const question = ++asked.current;
    setCalls({ kind: "loading" });
    setExported(null);
    void commands.agentAudit(auditFilter(filter, listing, null, opened)).then((result) => {
      if (question !== asked.current) return;
      if (result.status === "ok") {
        setCalls({ kind: "loaded", page: pageOf(result.data) });
        setFailure(null);
      } else {
        setCalls({ kind: "loaded", page: NO_CALLS });
        setFailure(errorText(t, "readAudit", result.error));
      }
    });
  }, [listing, filter, opened, t]);

  const loadMore = useCallback(async () => {
    if (listing === null || calls.kind !== "loaded") return;
    const question = ++asked.current;
    setLoadingMore(true);
    const result = await commands.agentAudit(auditFilter(filter, listing, nextCursor(calls.page.entries), opened));
    setLoadingMore(false);
    if (question !== asked.current) return;
    if (result.status === "ok") {
      const next = pageOf(result.data);
      setCalls({ kind: "loaded", page: { ...next, entries: withPage(calls.page.entries, next.entries) } });
      setFailure(null);
    } else setFailure(errorText(t, "readAudit", result.error));
  }, [listing, calls, filter, opened, t]);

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
      case "clearAudit":
        return t("agents.toolClearAudit");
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
  /** What the record of a clearing says went. */
  const clearedText = ({ count, oldestMs, newestMs }: AuditClearedItem): string => {
    const from = dayText(oldestMs ?? 0, i18n.language);
    return count === 1
      ? t("mcpPage.activity.clearedOne", { from })
      : t("mcpPage.activity.clearedMany", { count: numbers.format(count), from, to: dayText(newestMs ?? 0, i18n.language) });
  };
  /** The server or cluster entry a call was about, when it was about one. */
  const aboutOf = (entry: AuditEntryItem): ServerRef | null => entry.connection ?? entry.cluster ?? null;
  const filtered = filter.search.trim() !== "" || filter.tool !== "" || filter.outcome !== "" || filter.where !== "" || session !== null;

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
              <th scope="col">{t("mcpPage.activity.duration")}</th>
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
                    {entry.cleared != null ? (
                      clearedText(entry.cleared)
                    ) : (
                      entry.message !== "" && <div className="muted mcp-detail">{entry.message}</div>
                    )}
                  </td>
                  <td className="nowrap">
                    <span className={outcomeTone(entry.outcome)}>{outcomeName(entry.outcome)}</span>
                  </td>
                  <td className="nowrap">
                    {entry.durationMs == null ? <span className="muted">—</span> : durationText(entry.durationMs, i18n.language)}
                  </td>
                  <td title={entry.session == null ? undefined : t("mcpPage.activity.sessionId", { session: entry.session })}>{entry.client}</td>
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

  const total = calls.kind === "loaded" ? calls.page.total : 0;
  return (
    <>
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
            : total === 1
              ? t("mcpPage.activity.eventsOne")
              : t("mcpPage.activity.eventsMany", { count: numbers.format(total) })}
        </span>
        <span className="mcp-activity-actions">
          <button type="button" className="button" aria-haspopup="dialog" disabled={total === 0} onClick={() => setExporting("csv")}>
            {t("mcpPage.activity.exportCsv")}
          </button>
          <button type="button" className="button" aria-haspopup="dialog" disabled={total === 0} onClick={() => setExporting("json")}>
            {t("mcpPage.activity.exportJson")}
          </button>
          <button type="button" className="button" aria-haspopup="dialog" disabled={clearable === null} onClick={() => void askToClear()}>
            {t("mcpPage.activity.clear")}
          </button>
        </span>
      </div>
      {session !== null && (
        <p className="mcp-session-filter">
          <span>{t("mcpPage.activity.inSession", { client: session.client, start: exact.format(new Date(session.startedMs ?? 0)) })}</span>
          <button type="button" className="button" onClick={onLeaveSession}>
            {t("mcpPage.activity.allSessions")}
          </button>
        </p>
      )}
      {exported !== null && (
        <p className="muted mcp-exported" role="status">
          {exported}
        </p>
      )}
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
      {clearing !== null && <ClearActivity clearable={clearing} onClose={() => setClearing(null)} onCleared={cleared} />}
      {exporting !== null && listing !== null && (
        <ExportEvents
          format={exporting}
          filter={auditFilter(filter, listing, null, opened)}
          onClose={() => setExporting(null)}
          onExported={(count, file) => {
            setExporting(null);
            setExported(
              count === 1 ? t("mcpPage.activity.exportedOne", { file }) : t("mcpPage.activity.exportedMany", { count: numbers.format(count), file }),
            );
          }}
        />
      )}
    </>
  );
}
