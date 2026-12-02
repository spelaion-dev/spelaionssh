import { useEffect, useRef } from "react";
import type { Settings } from "../settings";
import { TerminalController } from "../terminal";

/** A terminal on the page, a view of session `session` (SSH-20). It stays mounted while its
 *  tab is open, on screen or not: a hidden one keeps parsing and acknowledging without
 *  drawing, so its tab shows its latest screen at once. The output never reaches React. */
export function TerminalView({
  session,
  visible,
  settings,
  label,
  onTitle,
}: {
  session: number;
  visible: boolean;
  settings: Settings;
  /** What assistive technology calls it: the session's name. */
  label: string;
  /** The program set the terminal's title: text from the server, as it came. */
  onTitle: (title: string) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const controller = useRef<TerminalController | null>(null);
  const initial = useRef(settings);
  const titleHandler = useRef(onTitle);
  titleHandler.current = onTitle;

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const terminal = new TerminalController(element, session, initial.current, {
      // The core's state reaches the tab through `sessionEvent`; this view does not keep it.
      onState: () => undefined,
      onGone: () => undefined,
      onTitle: (title) => titleHandler.current(title),
    });
    controller.current = terminal;
    return () => {
      terminal.dispose();
      controller.current = null;
    };
  }, [session]);

  useEffect(() => {
    controller.current?.setVisible(visible);
  }, [visible]);

  useEffect(() => {
    controller.current?.applySettings(settings);
  }, [settings]);

  return <div ref={host} className="terminal-host" role="group" aria-label={label} hidden={!visible} />;
}
