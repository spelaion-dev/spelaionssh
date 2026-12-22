import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AgentAccessItem,
  AgentRuleItem,
  AgentServersItem,
  AgentTargetItem,
  ApprovalEndpointItem,
  EnvironmentNameItem,
  LeftAccessItem,
} from "../bindings";
import { commands, events } from "../bindings";
import {
  type About,
  accessAt,
  asksTwice,
  capabilitiesOf,
  clusterTarget,
  folderName,
  has,
  INSIDE_CAPABILITIES,
  matching,
  SERVER_SWITCHES,
  serverKey,
  type ServerRef,
  serverTarget,
  type Switch,
  withCapability,
} from "../agents";
import { environmentName } from "../environment";
import { errorText } from "../errorText";
import { inOrder, onceListening } from "../follow";
import { couldDo, removeQuestion } from "../left";
import { sayText } from "../sessionState";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { PageBanner, PagePanel } from "./FullPage";
import { McpEveryAgent } from "./McpEveryAgent";

type State =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly listing: AgentServersItem }
  | { readonly kind: "failed"; readonly message: string };

/** A change to something guarded waiting for the person's two answers (MCP-8). */
type Confirming = {
  readonly about: About;
  readonly target: AgentTargetItem;
  readonly next: AgentAccessItem;
  /** It turns off the person's approval of each call in the app (ADR-034). */
  readonly endsApproval: boolean;
  readonly step: "first" | "second";
};

/** Servers or cluster entries under one folder: a team folder's, by its root, or the person's
 *  own (`null`), which come last, as SpelaionDB's MCP page lists its connections. */
type Group<T> = { readonly folder: string | null; readonly items: readonly T[] };

function groupsOf<T extends ServerRef>(items: readonly T[]): Group<T>[] {
  const folders: (string | null)[] = [];
  for (const item of items) {
    const folder = item.folder ?? null;
    if (folder !== null && !folders.includes(folder)) folders.push(folder);
  }
  if (items.some((item) => item.folder == null)) folders.push(null);
  return folders.map((folder) => ({ folder, items: items.filter((item) => (item.folder ?? null) === folder) }));
}

/** The MCP agents page's Security (SSH-64, SSH-232, MCP-2, MCP-6, MCP-8, CONT-12, ADR-035 §3),
 *  laid out as SpelaionDB's MCP page's: what holds for every agent (ADR-039), whether agents may propose new connections, and what
 *  agents may do on each server, in its containers and in each cluster entry's pods, grouped by
 *  folder, written to the person's `ssh/agents.toml` by the core. Agents get nothing by default.
 *  A guarded server or cluster is asked about twice before a capability is turned on, or before
 *  the approval of each call in the app (ADR-034) is turned off, and the core refuses it
 *  otherwise. Under them, the access given where there is no server (ADR-040), and apart that of
 *  folders that cannot be read now: each removed only when the person says so, asked once. */
export function McpSecurity() {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<State>({ kind: "loading" });
  const [query, setQuery] = useState("");
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [removing, setRemoving] = useState<LeftAccessItem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [passwordLeft, setPasswordLeft] = useState<string | null>(null);
  const [endpoint, setEndpoint] = useState<ApprovalEndpointItem | null>(null);
  const id = useId();
  useEffect(() => {
    void commands.approvalEndpoint().then(setEndpoint);
  }, []);
  /** Why this app does not answer agents' calls waiting for approval (ADR-034); none when it does. */
  const endpointProblem = (() => {
    if (endpoint === null) return null;
    switch (endpoint.kind) {
      case "open":
        return null;
      case "taken":
        return t("agents.approvalTaken", { address: endpoint.address });
      case "failed":
        return t("agents.approvalFailed", { detail: endpoint.detail });
      case "noPersonalFolder":
        return t("agents.approvalNoFolder");
      default: {
        const unknown: never = endpoint;
        return unknown;
      }
    }
  })();

  // A save here is read twice, for itself and for the change it announces: the older answer, which
  // may come last, never shows a switch as it was.
  const [asked] = useState(inOrder);
  const reload = useCallback(async () => {
    const newest = asked();
    const result = await commands.agentServers();
    if (!newest()) return;
    if (result.status === "ok") setState({ kind: "loaded", listing: result.data });
    else setState({ kind: "failed", message: errorText(t, "readAgents", result.error) });
  }, [t, asked]);
  // Read again when another window, or a waiting call's third button, changed what holds for every
  // agent, and first once this one listens, so that read-only is never shown off when it is on.
  useEffect(() => onceListening((changed) => events.agentRulesChanged.listen(changed), () => void reload()), [reload]);

  // ADR-035 §3: saved at once through the core, asking nothing, since every proposal is
  // reviewed before anything is written.
  const setProposing = async (on: boolean) => {
    const result = await commands.setProposeConnections(on);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "saveProposing", result.error));
    await reload();
  };

  const save = async (target: AgentTargetItem, next: AgentAccessItem, confirmedTwice: boolean) => {
    const result = await commands.setAgentAccess(target, next, confirmedTwice);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "saveAgents", result.error));
    await reload();
  };

  const removeLeft = async (left: LeftAccessItem) => {
    setRemoving(null);
    const result = await commands.removeLeftAccess(left);
    setFailure(result.status === "ok" ? null : errorText(t, "saveAgents", result.error));
    setPasswordLeft(result.status === "ok" && result.data === "mayRemain" ? t("folders.passwordsLeft", { servers: left.id }) : null);
    await reload();
  };

  const saveRule = async (rule: AgentRuleItem, confirmedTwice: boolean) => {
    const result = await commands.setAgentRule(rule, confirmedTwice);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "saveAgents", result.error));
    await reload();
  };

  const change = (about: About, capability: Switch, on: boolean) => {
    const [before, target, guarded] = (() => {
      switch (about.kind) {
        case "server":
          return [about.server.access, serverTarget(about.server, "server"), about.server.guarded] as const;
        case "containers":
          return [about.server.containers, serverTarget(about.server, "containers"), about.server.guarded] as const;
        case "cluster":
          return [about.cluster.access, clusterTarget(about.cluster), about.cluster.guarded] as const;
        default: {
          const unknown: never = about;
          return unknown;
        }
      }
    })();
    const next = withCapability(before, capability, on);
    if (asksTwice(guarded, before, next)) {
      setConfirming({ about, target, next, endsApproval: before.approveInApp && !next.approveInApp, step: "first" });
    } else void save(target, next, false);
  };

  const capabilityName = (capability: Switch): string => {
    switch (capability) {
      case "runCommands":
        return t("agents.runCommands");
      case "readFiles":
        return t("agents.readFiles");
      case "writeFiles":
        return t("agents.writeFiles");
      case "interactiveShells":
        return t("agents.interactiveShells");
      case "approveInApp":
        return t("agents.approveInApp");
      default: {
        const unknown: never = capability;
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
  /** How the page names what a switch is about, in a sentence. */
  const aboutName = (about: About): string => {
    switch (about.kind) {
      case "server":
        return serverName(about.server);
      case "containers":
        return t("agents.containersOf", { server: serverName(about.server) });
      case "cluster":
        return t("agents.podsOf", { cluster: clusterName(about.cluster) });
      default: {
        const unknown: never = about;
        return unknown;
      }
    }
  };
  const environmentOf = (about: About): EnvironmentNameItem | null => {
    switch (about.kind) {
      case "server":
      case "containers":
        return about.server.environment ?? null;
      case "cluster":
        return about.cluster.environment ?? null;
      default: {
        const unknown: never = about;
        return unknown;
      }
    }
  };
  const typeOf = (about: About): string => {
    const environment = environmentOf(about);
    return environment === null ? t("agents.unknownType") : environmentName(t, environment);
  };
  /** The type column: the environment type, and whether turning agents on asks twice. */
  const typeCell = (guarded: boolean, environment: EnvironmentNameItem | null | undefined) => {
    if (guarded) {
      return (
        <span className="mcp-access-guarded">
          {environment == null ? t("agents.guardedUnknown") : t("agents.guarded", { environment: environmentName(t, environment) })}
        </span>
      );
    }
    return environment == null ? <span className="muted">—</span> : <span>{environmentName(t, environment)}</span>;
  };
  /** The boxes a switch shows: a server itself has its own shells and the approval of each call
   *  in the app; its containers and a cluster's pods never (ADR-028, ADR-034). */
  const boxesOf = (about: About): readonly Switch[] => {
    switch (about.kind) {
      case "server":
        return SERVER_SWITCHES;
      case "containers":
      case "cluster":
        return INSIDE_CAPABILITIES;
      default: {
        const unknown: never = about;
        return unknown;
      }
    }
  };

  if (state.kind === "loading") return <p className="muted">{t("agents.loading")}</p>;
  if (state.kind === "failed") {
    return (
      <PageBanner tone="danger" role="alert">
        {state.message}
      </PageBanner>
    );
  }
  const { listing } = state;
  /** The boxes of one thing agents may be allowed in. */
  const boxes = (about: About, access: AgentAccessItem, key: string) => (
    <div className="agents-capabilities">
      {boxesOf(about).map((capability) => {
        const box = `${id}-${key}-${capability}`;
        return (
          <div key={capability} className="check-field">
            <input
              id={box}
              type="checkbox"
              className="checkbox"
              checked={has(access, capability)}
              disabled={listing.problem !== null}
              aria-label={t("agents.capabilityOn", { capability: capabilityName(capability), server: aboutName(about) })}
              onChange={(event) => change(about, capability, event.target.checked)}
            />
            <label htmlFor={box}>{capabilityName(capability)}</label>
          </div>
        );
      })}
    </div>
  );
  const typeName = (name: EnvironmentNameItem) => environmentName(t, name);
  const shown = matching(listing.servers, query, typeName);
  const shownClusters = matching(listing.clusters, query, typeName);
  /** A folder's row over its servers or cluster entries. */
  const folderRow = (folder: string | null, columns: number) => (
    <tr className="mcp-folder-row">
      <th colSpan={columns} scope="rowgroup">
        {folder === null ? <span>{t("mcpPage.security.personal")}</span> : <span title={folder}>{folderName(folder)}</span>}
      </th>
    </tr>
  );
  /** The access given where there is no server, or whose folder cannot be read now; no panel when
   *  there is none. */
  const leftPanel = (title: string, name: string, items: readonly LeftAccessItem[]) =>
    items.length > 0 && (
      <PagePanel title={title} titleId={`${id}-${name}`}>
        <table className="mcp-access" aria-labelledby={`${id}-${name}`}>
          <thead>
            <tr>
              <th scope="col">{t("left.path")}</th>
              <th scope="col">{t("left.couldDo")}</th>
              <th scope="col" aria-label={t("left.remove")} />
            </tr>
          </thead>
          {groupsOf(items).map((group) => (
            <tbody key={group.folder ?? ""} data-folder={group.folder ?? ""}>
              {folderRow(group.folder, 3)}
              {group.items.map((left) => {
                const path = left.kind === "cluster" ? t("agents.clusterNamed", { id: left.id }) : left.id;
                const could = couldDo(left);
                return (
                  <tr key={`${left.kind}-${serverKey(left)}`} className="agents-row" data-left={left.id}>
                    <td>
                      <div className="mcp-access-name">{path}</div>
                    </td>
                    <td>
                      {could.length === 0 ? (
                        <span className="muted">—</span>
                      ) : (
                        could.map((line) => <div key={line.key}>{sayText(t, line)}</div>)
                      )}
                    </td>
                    <td>
                      <button type="button" className="button" aria-label={t("left.removeAt", { path })} onClick={() => setRemoving(left)}>
                        {t("left.remove")}
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          ))}
        </table>
      </PagePanel>
    );
  const search = (
    <div className="tree-filter mcp-access-filter">
      <Icon name="search" />
      <input
        className="tree-filter-input"
        type="search"
        aria-label={t("agents.search")}
        placeholder={t("agents.search")}
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
    </div>
  );

  return (
    <div className="mcp-security">
      {listing.problem !== null && (
        <PageBanner tone="danger" role="alert">
          {t("agents.fileProblem", { detail: listing.problem })}
        </PageBanner>
      )}
      {failure !== null && (
        <PageBanner tone="danger" role="alert">
          {failure}
        </PageBanner>
      )}
      {passwordLeft !== null && (
        <PageBanner tone="warning" role="status">
          {passwordLeft}
        </PageBanner>
      )}
      {endpointProblem !== null && (
        <PageBanner tone="warning" role="status">
          {endpointProblem}
        </PageBanner>
      )}

      <McpEveryAgent listing={listing} save={saveRule} nameOf={aboutName} capabilityName={capabilityName} environmentNameOf={typeOf} />

      <PagePanel title={t("mcpPage.security.proposeTitle")} titleId={`${id}-propose`}>
        <div className="page-panel-body">
          <label className="check-field agents-propose">
            <input
              type="checkbox"
              className="checkbox"
              checked={listing.proposeConnections}
              disabled={listing.problem !== null}
              onChange={(event) => void setProposing(event.target.checked)}
            />
            <span className="check-text">
              <span className="mcp-switch-label">{t("agents.proposeConnections")}</span>
              <span className="muted">{t("agents.proposeConnectionsHelp")}</span>
            </span>
          </label>
        </div>
      </PagePanel>

      <PagePanel title={t("mcpPage.security.serversTitle")} titleId={`${id}-servers`} action={listing.servers.length + listing.clusters.length > 0 ? search : undefined}>
        <p className="muted page-panel-note">{t("agents.intro")}</p>
        <p className="muted page-panel-note">{t("agents.boundary")}</p>
        <table className="mcp-access" aria-labelledby={`${id}-servers`}>
          <thead>
            <tr>
              <th scope="col">{t("mcpPage.security.server")}</th>
              <th scope="col">{t("agents.onTheServer")}</th>
              <th scope="col">{t("agents.inItsContainers")}</th>
              <th scope="col">{t("mcpPage.security.type")}</th>
            </tr>
          </thead>
          {listing.servers.length === 0 || shown.length === 0 ? (
            <tbody>
              <tr>
                <td colSpan={4} className="muted">
                  {listing.servers.length === 0 ? t("agents.noServers") : t("agents.noMatch")}
                </td>
              </tr>
            </tbody>
          ) : (
            groupsOf(shown).map((group) => (
              <tbody key={group.folder ?? ""} data-folder={group.folder ?? ""}>
                {folderRow(group.folder, 4)}
                {group.items.map((server) => (
                  <tr key={serverKey(server)} className="agents-row" data-server={server.id}>
                    <td>
                      <div className="mcp-access-name">{server.id}</div>
                    </td>
                    <td>{boxes({ kind: "server", server }, accessAt(server, "server"), `${serverKey(server)}-server`)}</td>
                    <td>{boxes({ kind: "containers", server }, accessAt(server, "containers"), `${serverKey(server)}-containers`)}</td>
                    <td>{typeCell(server.guarded, server.environment)}</td>
                  </tr>
                ))}
              </tbody>
            ))
          )}
        </table>
      </PagePanel>

      <PagePanel title={t("mcpPage.security.clustersTitle")} titleId={`${id}-clusters`}>
        <p className="muted page-panel-note">{t("agents.clustersHelp")}</p>
        <table className="mcp-access" aria-labelledby={`${id}-clusters`}>
          <thead>
            <tr>
              <th scope="col">{t("mcpPage.security.cluster")}</th>
              <th scope="col">{t("mcpPage.security.inItsPods")}</th>
              <th scope="col">{t("mcpPage.security.type")}</th>
            </tr>
          </thead>
          {listing.clusters.length === 0 || shownClusters.length === 0 ? (
            <tbody>
              <tr>
                <td colSpan={3} className="muted">
                  {listing.clusters.length === 0 ? t("agents.noClusters") : t("agents.noMatch")}
                </td>
              </tr>
            </tbody>
          ) : (
            groupsOf(shownClusters).map((group) => (
              <tbody key={group.folder ?? ""} data-folder={group.folder ?? ""}>
                {folderRow(group.folder, 3)}
                {group.items.map((cluster) => (
                  <tr key={serverKey(cluster)} className="agents-row" data-cluster={cluster.id}>
                    <td>
                      <div className="mcp-access-name">{cluster.id}</div>
                    </td>
                    <td>{boxes({ kind: "cluster", cluster }, cluster.access, `cluster-${serverKey(cluster)}`)}</td>
                    <td>{typeCell(cluster.guarded, cluster.environment)}</td>
                  </tr>
                ))}
              </tbody>
            ))
          )}
        </table>
      </PagePanel>

      {leftPanel(
        t("left.noServerTitle"),
        "left",
        listing.left.filter((left) => left.place === "noServer"),
      )}
      {leftPanel(
        t("left.unavailableTitle"),
        "unavailable",
        listing.left.filter((left) => left.place === "unavailable"),
      )}

      {removing !== null && (
        <Dialog title={t("left.removeTitle")} size="md" onCancel={() => setRemoving(null)}>
          {removeQuestion(removing).map((line) => (
            <p key={line.key} className="dialog-text">
              {sayText(t, line)}
            </p>
          ))}
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setRemoving(null)}>
              {t("dialog.cancel")}
            </button>
            <button type="button" className="button button-danger" onClick={() => void removeLeft(removing)}>
              {t("left.removeConfirm")}
            </button>
          </div>
        </Dialog>
      )}

      {confirming !== null && (
        <Dialog
          title={
            confirming.step === "first"
              ? confirming.about.kind === "cluster"
                ? t("agents.confirmTitleCluster")
                : t("agents.confirmTitle")
              : t("agents.confirmAgainTitle")
          }
          size="md"
          onCancel={() => setConfirming(null)}
        >
          <p className="dialog-text">
            {t(confirming.step === "first" ? "agents.confirmBody" : "agents.confirmAgainBody", {
              server: aboutName(confirming.about),
              environment: typeOf(confirming.about),
              capabilities: capabilitiesOf(confirming.next).map(capabilityName).join(", "),
            })}
          </p>
          {confirming.endsApproval && <p className="dialog-text">{t("agents.confirmEndsApproval")}</p>}
          <p className="dialog-note">{t("agents.boundary")}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setConfirming(null)}>
              {t("dialog.cancel")}
            </button>
            {confirming.step === "first" ? (
              <button type="button" className="button button-primary" onClick={() => setConfirming({ ...confirming, step: "second" })}>
                {t("agents.confirmContinue")}
              </button>
            ) : (
              <button
                type="button"
                className="button button-danger"
                onClick={() => {
                  const { target, next } = confirming;
                  setConfirming(null);
                  void save(target, next, true);
                }}
              >
                {t("agents.confirmTurnOn")}
              </button>
            )}
          </div>
        </Dialog>
      )}
    </div>
  );
}
