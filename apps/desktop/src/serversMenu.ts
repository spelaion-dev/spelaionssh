// The Servers menu of the menu bar (SSH-137, CONN-9): the pinned and recent servers and the
// whole tree, as `serversMenu` in `atHand.ts` lays them out. A native menu: on Windows and
// Linux the window's own menu bar, on macOS a menu of the system's bar after its usual ones,
// set by whichever window has the focus. Picking a server is the same as opening it from the
// side panel: the page's own path, which the core checks.
import { LogicalPosition } from "@tauri-apps/api/dpi";
import { Menu, type MenuItemOptions, type PredefinedMenuItemOptions, Submenu, type SubmenuOptions } from "@tauri-apps/api/menu";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef } from "react";
import type { MenuNode } from "./atHand";
import type { Connection } from "./connections";
import { onMac } from "./keymap";

type ItemOptions = MenuItemOptions | SubmenuOptions | PredefinedMenuItemOptions;

/** Where the menu pops up when a command asks for it, from the window's top left corner. */
const POPUP_AT = new LogicalPosition(8, 8);

function optionsOf(node: MenuNode, open: (connection: Connection) => void): ItemOptions {
  switch (node.kind) {
    case "server":
      return { text: node.label, action: () => open(node.connection) };
    case "folder":
      return { text: node.label, items: node.children.map((child) => optionsOf(child, open)) };
    case "separator":
      return { item: "Separator" };
    case "empty":
      return { text: node.label, enabled: false };
    default: {
      const unknown: never = node;
      return unknown;
    }
  }
}

/** Puts this window's Servers menu in the menu bar, built again whenever `nodes` or `title`
 *  change; what it returns pops the same menu up from the keyboard (the "Servers menu" command),
 *  as a menu bar is not always reached by keys while a terminal has them. A menu the system
 *  refuses leaves the window as it was. */
export function useServersMenu(nodes: readonly MenuNode[], title: string, open: (connection: Connection) => void): () => void {
  const openRef = useRef(open);
  openRef.current = open;
  const bar = useRef<{ readonly menu: Menu; readonly servers: Submenu } | null>(null);
  const built = useRef(0);

  useEffect(() => {
    const turn = ++built.current;
    const build = async () => {
      const servers = await Submenu.new({ text: title, items: nodes.map((node) => optionsOf(node, (connection) => openRef.current(connection))) });
      let menu: Menu;
      if (onMac()) {
        menu = await Menu.default();
        await menu.append(servers);
      } else {
        menu = await Menu.new({ items: [servers] });
      }
      // A newer build started meanwhile: this one is dropped.
      if (turn !== built.current) {
        void menu.close();
        void servers.close();
        return;
      }
      if (onMac()) {
        if (await getCurrentWindow().isFocused()) await menu.setAsAppMenu();
      } else {
        await menu.setAsWindowMenu();
      }
      const previous = bar.current;
      bar.current = { menu, servers };
      if (previous) {
        void previous.menu.close();
        void previous.servers.close();
      }
    };
    void build().catch(() => undefined);
  }, [nodes, title]);

  // On macOS the bar is the system's: the window in front puts its own menu there.
  useEffect(() => {
    if (!onMac()) return;
    const listening = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (focused && bar.current) void bar.current.menu.setAsAppMenu().catch(() => undefined);
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  return useCallback(() => {
    void bar.current?.servers.popup(POPUP_AT).catch(() => undefined);
  }, []);
}
