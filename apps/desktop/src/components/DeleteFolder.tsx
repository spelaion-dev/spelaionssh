import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { FolderContentsItem } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import type { Folder } from "../tree";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** "Delete folder?" (CONN-6): says how many servers and folders go with it, as the configuration
 *  counts them, and deletes only what was said: when the folder holds something else by then, it
 *  is refused and the new count shown. */
export function DeleteFolder({
  folder,
  onCancel,
  onDeleted,
}: {
  folder: Folder;
  onCancel: () => void;
  /** The servers whose password the keychain may still hold. */
  onDeleted: (passwordsLeft: readonly string[]) => void;
}) {
  const { t } = useTranslation("shell");
  const [contents, setContents] = useState<FolderContentsItem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const { team, path } = folder;
  const count = useCallback(async () => {
    const result = await commands.folderContents({ team, path });
    if (result.status === "ok") setContents(result.data);
    else {
      setContents(null);
      setFailure(errorText(t, "deleteFolder", result.error));
    }
  }, [team, path, t]);
  useEffect(() => {
    void count();
  }, [count]);
  const remove = async () => {
    if (contents === null) return;
    setDeleting(true);
    setFailure(null);
    const result = await commands.deleteFolder({ team, path }, contents);
    if (result.status === "ok") {
      onDeleted(result.data);
      return;
    }
    setFailure(errorText(t, "deleteFolder", result.error));
    await count();
    setDeleting(false);
  };
  return (
    <Dialog title={t("folders.deleteTitle")} size="sm" onCancel={onCancel}>
      <p className="dialog-text">
        {contents === null
          ? t("folders.counting", { name: folder.name })
          : contents.servers === 0 && contents.folders === 0
            ? t("folders.deleteEmpty", { name: folder.name })
            : t("folders.deleteBody", {
                name: folder.name,
                servers: String(contents.servers),
                folders: String(contents.folders),
              })}
      </p>
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-danger" disabled={deleting || contents === null} onClick={() => void remove()}>
          {t("folders.deleteConfirm")}
        </button>
      </div>
    </Dialog>
  );
}
