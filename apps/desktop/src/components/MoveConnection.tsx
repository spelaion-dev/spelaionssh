import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ConnectionMovedItem_Serialize, FolderMovedItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { type Connection, displayName } from "../connections";
import { errorText } from "../errorText";
import { type Folder, folderMoveTargets, folderOf, type MoveTarget } from "../tree";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** A target as one value of the select: its team folder's root and its path. */
function valueOf(target: { readonly team: string | null; readonly path: string }): string {
  return `${target.team ?? ""}\u0000${target.path}`;
}

/** "Move to…": the keyboard's way to do what dragging a server onto a folder does, and the way
 *  to move one into a team folder or out of one (SSH-88, TEAM-10). The configuration moves the
 *  file as it is, never over another server; into a team folder it is one new file there. */
export function MoveConnection({
  connection,
  targets,
  onCancel,
  onMoved,
}: {
  connection: Connection;
  /** Every folder it can go to, in every layer the app may save in. */
  targets: readonly MoveTarget[];
  onCancel: () => void;
  onMoved: (moved: ConnectionMovedItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <MoveTo
      name={displayName(connection)}
      from={{ team: connection.key.folder, path: folderOf(connection.key.id) }}
      targets={targets}
      help={t("moveConnection.help")}
      confirm={t("moveConnection.confirm")}
      onCancel={onCancel}
      onMove={async (chosen) => {
        const result = await commands.moveConnection(connection.key, chosen.path, chosen.team);
        if (result.status === "error") return errorText(t, "move", result.error);
        onMoved(result.data);
        return null;
      }}
    />
  );
}

/** "Move to…" of a folder (CONN-6): with all that is in it, into any folder but itself and those
 *  below it. */
export function MoveFolder({
  folder,
  targets,
  onCancel,
  onMoved,
}: {
  folder: Folder;
  targets: readonly MoveTarget[];
  onCancel: () => void;
  onMoved: (moved: FolderMovedItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <MoveTo
      name={folder.name}
      from={{ team: folder.team, path: folderOf(folder.path) }}
      targets={folderMoveTargets(targets, folder)}
      help={t("folders.moveHelp")}
      confirm={t("folders.moveConfirm")}
      onCancel={onCancel}
      onMove={async (chosen) => {
        const result = await commands.moveFolder({ team: folder.team, path: folder.path }, { team: chosen.team, path: chosen.path });
        if (result.status === "error") return errorText(t, "moveFolder", result.error);
        onMoved(result.data);
        return null;
      }}
    />
  );
}

function MoveTo({
  name,
  from,
  targets,
  help,
  confirm,
  onCancel,
  onMove,
}: {
  name: string;
  /** The folder it is in now. */
  from: { readonly team: string | null; readonly path: string };
  targets: readonly MoveTarget[];
  help: string;
  confirm: string;
  onCancel: () => void;
  /** Moves it: why it did not, or `null`. */
  onMove: (target: MoveTarget) => Promise<string | null>;
}) {
  const { t } = useTranslation("shell");
  const current = valueOf(from);
  const [target, setTarget] = useState(targets.map(valueOf).find((value) => value !== current) ?? current);
  const [failure, setFailure] = useState<string | null>(null);
  const [moving, setMoving] = useState(false);
  const id = useId();
  const chosen = targets.find((candidate) => valueOf(candidate) === target);
  const move = async () => {
    if (!chosen) return;
    setMoving(true);
    setFailure(null);
    const why = await onMove(chosen);
    setMoving(false);
    setFailure(why);
  };
  const label = (candidate: MoveTarget): string => {
    const path = candidate.path === "" ? t("moveConnection.top") : candidate.path;
    return t("moveConnection.inPlace", { place: candidate.teamName ?? t("places.personal"), path });
  };
  return (
    <Dialog title={t("moveConnection.title", { name })} size="sm" onCancel={onCancel}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void move();
        }}
      >
        <div className="field">
          <label htmlFor={`${id}-folder`}>{t("moveConnection.folder")}</label>
          <select
            id={`${id}-folder`}
            className="input input-code"
            data-autofocus
            value={target}
            onChange={(event) => setTarget(event.target.value)}
          >
            {targets.map((candidate) => (
              <option
                key={valueOf(candidate)}
                value={valueOf(candidate)}
                disabled={valueOf(candidate) === current}
                title={candidate.team ?? undefined}
              >
                {label(candidate)}
              </option>
            ))}
          </select>
          <p className="field-help">{help}</p>
        </div>
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={moving || target === current || !chosen}>
            {confirm}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
