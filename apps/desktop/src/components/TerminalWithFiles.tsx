import { type ComponentProps, useCallback, useRef, useState } from "react";
import type { ConnectionKey } from "../connections";
import { type BesideTerminal, FileExplorer } from "./FileExplorer";
import { type PathAction, TerminalView } from "./TerminalView";

/** A session's terminal and, beside it, its server's files when they are shown (SSH-53): what
 *  the terminal tells the explorer goes through here (SSH-58, FILE-7). The directory its shell
 *  last reported, whether the explorer follows it, and a path chosen in the terminal's menu are
 *  states of this page alone, kept while the tab is open, the explorer shown or not. */
export function TerminalWithFiles({
  files,
  ...terminal
}: Omit<ComponentProps<typeof TerminalView>, "onDirectory" | "onPath"> & {
  /** The server's files, `null` when it has none (Telnet, a quick connection, this machine's
   *  container). */
  files: {
    readonly connection: ConnectionKey;
    readonly name: string;
    /** The container of the server whose files these are (SSH-97); `null` for the server's. */
    readonly container: NonNullable<ComponentProps<typeof FileExplorer>["container"]> | null;
    /** The files panel is shown beside the terminal. */
    readonly shown: boolean;
    /** Shows it. */
    readonly onShow: () => void;
  } | null;
}) {
  const [directory, setDirectory] = useState<string | null>(null);
  const [follow, setFollow] = useState(false);
  const [asked, setAsked] = useState<BesideTerminal["asked"]>(null);
  const nextAsk = useRef(1);
  const onPath = (action: PathAction, text: string) => {
    setAsked({ id: nextAsk.current++, action, text });
    if (files && !files.shown) files.onShow();
  };
  // Each path asked for is acted on once: a files panel closed and shown again does not repeat it.
  const onAnswered = useCallback((id: number) => setAsked((now) => (now?.id === id ? null : now)), []);
  return (
    <div className="tab-split">
      <TerminalView {...terminal} onDirectory={setDirectory} onPath={files ? onPath : null} />
      {/* Beside the terminal, on the session's connection when it can be (ADR-021). */}
      {files?.shown && (
        <FileExplorer
          connection={files.connection}
          name={files.name}
          container={files.container}
          terminal={{ directory, follow, onFollow: setFollow, asked, onAnswered }}
        />
      )}
    </div>
  );
}
