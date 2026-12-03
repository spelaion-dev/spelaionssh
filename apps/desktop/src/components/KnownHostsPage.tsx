import { type FormEvent, useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { KnownHostsItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { type HostLine, pageOf } from "../knownHosts";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

type State =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly listing: KnownHostsItem_Serialize }
  | { readonly kind: "failed"; readonly message: string };

/** A line about to be removed, and what it is. */
type Removing = { readonly line: HostLine; readonly what: "key" | "authority" };

/** The known hosts page (SSH-132, AUTH-7, ADR-007), a category of Settings: the keys accepted
 *  in the app and the trusted host certificate authorities, each removable after a question
 *  that shows what goes; the revoked keys; and the person's own `known_hosts` and each team
 *  folder's, read-only. Every change is the core's, in the app's own file; nothing here
 *  connects to anything. `query` starts the search (the changed-key error opens it at its
 *  host). */
export function KnownHostsPage({ query: initialQuery = "" }: { query?: string }) {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<State>({ kind: "loading" });
  const [query, setQuery] = useState(initialQuery);
  const [removing, setRemoving] = useState<Removing | null>(null);
  const [adding, setAdding] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const id = useId();

  const reload = useCallback(async () => {
    const result = await commands.knownHosts();
    if (result.status === "ok") setState({ kind: "loaded", listing: result.data });
    else setState({ kind: "failed", message: errorText(t, "readKnownHosts", result.error) });
  }, [t]);
  useEffect(() => {
    void reload();
  }, [reload]);

  const remove = async (target: Removing) => {
    const result = await commands.forgetKnownHost(target.line.line, target.line.text);
    setRemoving(null);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "removeKnownHost", result.error));
    await reload();
  };

  if (state.kind === "loading") return <p className="field-help">{t("knownHosts.loading")}</p>;
  if (state.kind === "failed") {
    return (
      <p className="settings-banner" role="alert">
        <Icon name="error" />
        <span>{state.message}</span>
      </p>
    );
  }
  const page = pageOf(state.listing, query);
  const hostsText = (line: HostLine) => line.hosts ?? t("knownHosts.hashed");

  const row = (line: HostLine, file: string, action: Removing["what"] | null) => (
    <li key={`${file}:${line.line}`} className="host-row">
      <div className="host-text">
        <span className="host-hosts">{hostsText(line)}</span>
        <span className="host-key">
          {line.algorithm ?? ""} {line.fingerprint ?? ""}
        </span>
        {line.problem !== null && (
          <span className="host-problem">
            <Icon name="error" />
            {t("knownHosts.lineProblem", { detail: line.problem })}
          </span>
        )}
        <span className="host-where">
          {file === page.appFile ? t("knownHosts.line", { line: line.line }) : t("knownHosts.where", { file, line: line.line })}
        </span>
      </div>
      {action !== null && (
        <button
          type="button"
          className="button"
          aria-label={t(action === "key" ? "knownHosts.removeKeyNamed" : "knownHosts.removeAuthorityNamed", {
            hosts: hostsText(line),
          })}
          onClick={() => setRemoving({ line, what: action })}
        >
          {t("knownHosts.remove")}
        </button>
      )}
    </li>
  );

  return (
    <div className="known-hosts">
      <p className="field-help">{t("knownHosts.intro", { file: page.appFile })}</p>
      <div className="tree-filter known-hosts-filter">
        <Icon name="search" />
        <input
          id={`${id}-search`}
          className="tree-filter-input"
          type="search"
          aria-label={t("knownHosts.search")}
          placeholder={t("knownHosts.search")}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>
      {failure !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}

      <section className="host-group" aria-labelledby={`${id}-accepted`}>
        <h4 id={`${id}-accepted`} className="host-group-title">
          {t("knownHosts.accepted")}
        </h4>
        <p className="field-help">{t("knownHosts.acceptedHelp")}</p>
        {page.accepted.length === 0 ? (
          <p className="field-help">{query ? t("knownHosts.noMatch") : t("knownHosts.noneAccepted")}</p>
        ) : (
          <ul className="host-list">{page.accepted.map((line) => row(line, page.appFile, "key"))}</ul>
        )}
      </section>

      <section className="host-group" aria-labelledby={`${id}-authorities`}>
        <h4 id={`${id}-authorities`} className="host-group-title">
          {t("knownHosts.authorities")}
        </h4>
        <p className="field-help">{t("knownHosts.authoritiesHelp")}</p>
        {page.authorities.length === 0 ? (
          <p className="field-help">{query ? t("knownHosts.noMatch") : t("knownHosts.noAuthorities")}</p>
        ) : (
          <ul className="host-list">{page.authorities.map((line) => row(line, page.appFile, "authority"))}</ul>
        )}
        {adding ? (
          <AddAuthority
            onCancel={() => setAdding(false)}
            onAdded={() => {
              setAdding(false);
              void reload();
            }}
          />
        ) : (
          <div>
            <button type="button" className="button" onClick={() => setAdding(true)}>
              <Icon name="add" />
              {t("knownHosts.addAuthority")}
            </button>
          </div>
        )}
      </section>

      <section className="host-group" aria-labelledby={`${id}-revoked`}>
        <h4 id={`${id}-revoked`} className="host-group-title">
          {t("knownHosts.revoked")}
        </h4>
        <p className="field-help">{t("knownHosts.revokedHelp")}</p>
        {page.revoked.length === 0 ? (
          <p className="field-help">{query ? t("knownHosts.noMatch") : t("knownHosts.noneRevoked")}</p>
        ) : (
          <ul className="host-list">{page.revoked.map(({ file, line }) => row(line, file, null))}</ul>
        )}
      </section>

      {page.readOnly.map(({ file, kind, lines }) => (
        <section key={file.file} className="host-group" aria-label={file.file}>
          <h4 className="host-group-title">{kind === "user" ? t("knownHosts.yours") : t("knownHosts.team")}</h4>
          <p className="field-help">
            {t(kind === "user" ? "knownHosts.yoursHelp" : "knownHosts.teamHelp", { file: file.file })}
          </p>
          {file.problem !== null && (
            <p className="settings-banner" role="status">
              <Icon name="error" />
              <span>{t("knownHosts.fileProblem", { detail: file.problem })}</span>
            </p>
          )}
          {lines.length === 0 ? (
            <p className="field-help">{query ? t("knownHosts.noMatch") : t("knownHosts.empty")}</p>
          ) : (
            <ul className="host-list">{lines.map((line) => row(line, file.file, null))}</ul>
          )}
        </section>
      ))}

      {removing !== null && (
        <Dialog
          title={removing.what === "key" ? t("knownHosts.removeKeyTitle") : t("knownHosts.removeAuthorityTitle")}
          size="md"
          onCancel={() => setRemoving(null)}
        >
          <p className="dialog-text">
            {t(removing.what === "key" ? "knownHosts.removeKeyBody" : "knownHosts.removeAuthorityBody", {
              hosts: hostsText(removing.line),
              file: page.appFile,
              line: removing.line.line,
            })}
          </p>
          <pre className="paste-preview">{removing.line.text}</pre>
          <p className="dialog-note host-remove-note">{t("knownHosts.removeNote")}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setRemoving(null)}>
              {t("dialog.cancel")}
            </button>
            <button type="button" className="button button-danger" onClick={() => void remove(removing)}>
              {removing.what === "key" ? t("knownHosts.removeKey") : t("knownHosts.removeAuthority")}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}

/** The form that trusts one more authority: the hosts it speaks for and its public key. */
function AddAuthority({ onCancel, onAdded }: { onCancel: () => void; onAdded: () => void }) {
  const { t } = useTranslation("shell");
  const [hosts, setHosts] = useState("");
  const [key, setKey] = useState("");
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const id = useId();
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    setSaving(true);
    const result = await commands.trustHostAuthority(hosts, key);
    setSaving(false);
    if (result.status === "ok") onAdded();
    else setFailure(errorText(t, "trustAuthority", result.error));
  };
  return (
    <form className="form known-hosts-add" noValidate onSubmit={(event) => void submit(event)}>
      <div className="field">
        <label htmlFor={`${id}-hosts`}>{t("knownHosts.authorityHosts")}</label>
        <input
          id={`${id}-hosts`}
          className="input input-code"
          autoComplete="off"
          spellCheck={false}
          data-autofocus
          value={hosts}
          onChange={(event) => setHosts(event.target.value)}
          aria-describedby={`${id}-hosts-help`}
        />
        <p id={`${id}-hosts-help`} className="field-help">
          {t("knownHosts.authorityHostsHelp")}
        </p>
      </div>
      <div className="field">
        <label htmlFor={`${id}-key`}>{t("knownHosts.authorityKey")}</label>
        <textarea
          id={`${id}-key`}
          className="input input-code known-hosts-key"
          spellCheck={false}
          value={key}
          onChange={(event) => setKey(event.target.value)}
          aria-describedby={`${id}-key-help`}
        />
        <p id={`${id}-key-help`} className="field-help">
          {t("knownHosts.authorityKeyHelp")}
        </p>
      </div>
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      <div className="known-hosts-add-actions">
        <button type="button" className="button" onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="submit" className="button button-primary" disabled={saving}>
          {t("knownHosts.addAuthorityConfirm")}
        </button>
      </div>
    </form>
  );
}
