import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { FolderMovedItem_Serialize, TreeFolderItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import type { Folder } from "../tree";
import { Dialog } from "./Dialog";
import { TextField } from "./Fields";
import { Icon } from "./Icons";

/** "New folder…" and "Rename…" of the connection tree's folders (CONN-6): one name. Whether it
 *  can be a folder's, and whether it is free, are the configuration's to say. */
export function NewFolder({
  parent,
  onCancel,
  onCreated,
}: {
  /** The folder it is created in: a layer's top, or a folder of it. */
  parent: Folder;
  onCancel: () => void;
  onCreated: (folder: TreeFolderItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <FolderName
      title={parent.name === "" ? t("folders.newTitle") : t("folders.newInTitle", { name: parent.name })}
      confirm={t("folders.create")}
      initial=""
      onCancel={onCancel}
      onName={async (name) => {
        const result = await commands.createFolder({ team: parent.team, path: parent.path }, name);
        if (result.status === "error") return errorText(t, "createFolder", result.error);
        onCreated(result.data);
        return null;
      }}
    />
  );
}

export function RenameFolder({
  folder,
  onCancel,
  onRenamed,
}: {
  folder: Folder;
  onCancel: () => void;
  onRenamed: (moved: FolderMovedItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <FolderName
      title={t("folders.renameTitle", { name: folder.name })}
      confirm={t("folders.renameConfirm")}
      initial={folder.name}
      onCancel={onCancel}
      onName={async (name) => {
        const result = await commands.renameFolder({ team: folder.team, path: folder.path }, name);
        if (result.status === "error") return errorText(t, "renameFolder", result.error);
        onRenamed(result.data);
        return null;
      }}
    />
  );
}

function FolderName({
  title,
  confirm,
  initial,
  onCancel,
  onName,
}: {
  title: string;
  confirm: string;
  initial: string;
  onCancel: () => void;
  /** Does it with the name typed: why it was not done, or `null`. */
  onName: (name: string) => Promise<string | null>;
}) {
  const { t } = useTranslation("shell");
  const [name, setName] = useState(initial);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const submit = async () => {
    if (busy) return;
    setBusy(true);
    setFailure(null);
    const why = await onName(name);
    setBusy(false);
    setFailure(why);
  };
  return (
    <Dialog title={title} size="sm" onCancel={onCancel}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <TextField id={`${id}-name`} label={t("folders.name")} value={name} onChange={setName} autoFocus />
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
          <button type="submit" className="button button-primary" disabled={busy || name.trim() === "" || name === initial}>
            {confirm}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
