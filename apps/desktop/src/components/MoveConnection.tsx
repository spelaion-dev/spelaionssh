import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ConnectionKeyItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { type Connection, displayName } from "../connections";
import { errorText } from "../errorText";
import { folderOf, type MoveTarget } from "../tree";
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
  onMoved: (key: ConnectionKeyItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  const current = valueOf({ team: connection.key.folder, path: folderOf(connection.key.id) });
  const [target, setTarget] = useState(targets.map(valueOf).find((value) => value !== current) ?? current);
  const [failure, setFailure] = useState<string | null>(null);
  const [moving, setMoving] = useState(false);
  const id = useId();
  const chosen = targets.find((candidate) => valueOf(candidate) === target);
  const move = async () => {
    if (!chosen) return;
    setMoving(true);
    setFailure(null);
    const result = await commands.moveConnection(connection.key, chosen.path, chosen.team);
    setMoving(false);
    if (result.status === "ok") onMoved(result.data);
    else setFailure(errorText(t, "move", result.error));
  };
  const label = (candidate: MoveTarget): string => {
    const path = candidate.path === "" ? t("moveConnection.top") : candidate.path;
    return t("moveConnection.inPlace", { place: candidate.teamName ?? t("places.personal"), path });
  };
  return (
    <Dialog title={t("moveConnection.title", { name: displayName(connection) })} size="sm" onCancel={onCancel}>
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
          <p className="field-help">{t("moveConnection.help")}</p>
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
            {t("moveConnection.confirm")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
