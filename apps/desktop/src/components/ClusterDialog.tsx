import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ClearedItem, ClusterFields, ClusterKeyItem_Serialize, WorkloadKindItem } from "../bindings";
import { commands } from "../bindings";
import { labelsText, parseLabels } from "../clusters";
import { errorText } from "../errorText";
import type { Place } from "../teams";
import { Dialog } from "./Dialog";
import { SelectField, TextField } from "./Fields";

/** What the editor does: a new entry, saved where the person chooses among `places` (ADR-014's
 *  rule 7), or an entry's file. */
export type ClusterDialogMode =
  | { readonly kind: "add"; readonly places: readonly Place[] }
  | { readonly kind: "edit"; readonly key: ClusterKeyItem_Serialize; readonly fields: ClusterFields };

type PodsChoice = "all" | "selector" | "workload";

const KINDS: readonly WorkloadKindItem[] = ["deployment", "statefulSet", "daemonSet", "job"];

/** A new entry starts with each person's own context, as a team folder's entries are written. */
const NEW_CONTEXT = "${user.kube_context}";

/** The editor of a cluster entry (SSH-199, CONT-11): its name, environment type, context,
 *  namespace, the server whose `kubectl` reaches it and which pods it means. There is no field
 *  for a `kubectl`, a kubeconfig or a credential: those are each person's own settings. */
export function ClusterDialog({
  mode,
  onSaved,
  onCancel,
}: {
  mode: ClusterDialogMode;
  /** Saved; `cleared` is what was removed from a new entry's path first. */
  onSaved: (key: ClusterKeyItem_Serialize, cleared: readonly ClearedItem[]) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const field = (name: string) => `${id}-${name}`;
  const start = mode.kind === "edit" ? mode.fields : null;
  const [team, setTeam] = useState<string | null>(null);
  const [name, setName] = useState(start?.name ?? "");
  const [description, setDescription] = useState(start?.description ?? "");
  const [env, setEnv] = useState(start?.env ?? "");
  const [context, setContext] = useState(start?.context ?? NEW_CONTEXT);
  const [namespace, setNamespace] = useState(start?.namespace ?? "");
  const [server, setServer] = useState(start?.server ?? "");
  const [choice, setChoice] = useState<PodsChoice>(start?.pods.kind ?? "all");
  const [labels, setLabels] = useState(start?.pods.kind === "selector" ? labelsText(start.pods.labels) : "");
  const [workloadKind, setWorkloadKind] = useState<WorkloadKindItem>(start?.pods.kind === "workload" ? start.pods.workloadKind : "deployment");
  const [workloadName, setWorkloadName] = useState(start?.pods.kind === "workload" ? start.pods.name : "");
  const [problem, setProblem] = useState<"context" | "namespace" | "labels" | "workload" | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    const parsed = choice === "selector" ? parseLabels(labels) : null;
    const missing =
      context.trim() === ""
        ? "context"
        : namespace.trim() === ""
          ? "namespace"
          : choice === "selector" && parsed === null
            ? "labels"
            : choice === "workload" && workloadName.trim() === ""
              ? "workload"
              : null;
    setProblem(missing);
    if (missing !== null) return;
    const fields: ClusterFields = {
      name,
      description,
      env,
      context,
      namespace,
      server,
      pods:
        choice === "selector" && parsed !== null
          ? { kind: "selector", labels: parsed }
          : choice === "workload"
            ? { kind: "workload", workloadKind, name: workloadName }
            : { kind: "all" },
    };
    setSaving(true);
    setFailure(null);
    if (mode.kind === "add") {
      const added = await commands.addCluster(fields, team);
      setSaving(false);
      if (added.status === "ok") onSaved(added.data.key, added.data.cleared);
      else setFailure(errorText(t, "saveCluster", added.error));
      return;
    }
    const edited = await commands.editCluster(mode.key, fields);
    setSaving(false);
    if (edited.status === "ok") onSaved(mode.key, []);
    else setFailure(errorText(t, "saveCluster", edited.error));
  };

  return (
    <Dialog title={mode.kind === "add" ? t("clusters.addTitle") : t("clusters.editTitle")} size="md" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        {mode.kind === "add" && mode.places.length > 1 && (
          <SelectField
            id={field("place")}
            label={t("places.saveIn")}
            value={team ?? ""}
            options={mode.places.map((place) => ({ value: place.team ?? "", label: place.name ?? t("places.personal") }))}
            onChange={(value) => setTeam(value === "" ? null : value)}
            help={t("places.saveInHelp")}
          />
        )}
        <TextField id={field("name")} label={t("clusters.name")} value={name} onChange={setName} help={t("clusters.nameHelp")} autoFocus />
        <TextField id={field("description")} label={t("clusters.description")} value={description} onChange={setDescription} />
        <TextField id={field("env")} label={t("clusters.env")} value={env} onChange={setEnv} help={t("clusters.envHelp")} code />
        <TextField
          id={field("context")}
          label={t("clusters.context")}
          value={context}
          onChange={setContext}
          help={t("clusters.contextHelp")}
          error={problem === "context" ? t("clusters.required") : null}
          code
        />
        <TextField
          id={field("namespace")}
          label={t("clusters.namespace")}
          value={namespace}
          onChange={setNamespace}
          error={problem === "namespace" ? t("clusters.required") : null}
          code
        />
        <TextField id={field("server")} label={t("clusters.server")} value={server} onChange={setServer} help={t("clusters.serverHelp")} code />
        <SelectField
          id={field("pods")}
          label={t("clusters.pods")}
          value={choice}
          options={[
            { value: "all", label: t("clusters.podsAll") },
            { value: "selector", label: t("clusters.podsSelector") },
            { value: "workload", label: t("clusters.podsWorkload") },
          ]}
          onChange={setChoice}
        />
        {choice === "selector" && (
          <TextField
            id={field("labels")}
            label={t("clusters.labels")}
            value={labels}
            onChange={setLabels}
            help={t("clusters.labelsHelp")}
            error={problem === "labels" ? t("clusters.labelsProblem") : null}
            code
          />
        )}
        {choice === "workload" && (
          <>
            <SelectField
              id={field("workloadKind")}
              label={t("clusters.workloadKind")}
              value={workloadKind}
              options={KINDS.map((kind) => ({ value: kind, label: t(`pods.kind.${kind}`) }))}
              onChange={setWorkloadKind}
            />
            <TextField
              id={field("workloadName")}
              label={t("clusters.workloadName")}
              value={workloadName}
              onChange={setWorkloadName}
              error={problem === "workload" ? t("clusters.required") : null}
              code
            />
          </>
        )}
        {failure !== null && (
          <p className="dialog-error" role="alert">
            {failure}
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={saving}>
            {t("clusters.save")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
