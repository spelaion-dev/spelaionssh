# Desktop UI guidelines

These guidelines set how SpelaionSSH's desktop app looks and behaves: its look, where actions
and shortcuts go, and how dialogs, errors and long operations read. Read them before any UI
change. They start from SpelaionDB's `docs/ui-guidelines.md`, as ADR-002 decides, so both
products look and read the same, and they add only what a terminal needs. Accepted ADRs and
`AGENTS.md` take precedence.

The values live in `apps/desktop/src/styles.css`, in its `:root` and `:root[data-theme="dark"]`
blocks; this document names their roles and says how to use them. The build enforces the parts
a machine can check (see "Checks in the build").

## Direction

SpelaionSSH is a terminal workbench, not a dashboard: people spend hours in it reading output,
host names and paths. The goal is an interface that is calm, clear, compact and current, and
each of those words is a rule:

- **Calm.** Neutral surfaces and one accent. Color only carries meaning: selection, focus, the
  primary action and status. The workspace is a few compact panels on the window's surface
  (the tab strip and the terminals, as SpelaionDB's ADR-099 and ADR-106 draw its editor and
  results); nothing else is a card, one shadow lifts the terminal, and there are no decorative
  gradients or tinted panels.
- **Clear.** Hierarchy comes from size, weight and space, in that order, not from boxes, lines
  or color. Each surface has one obvious primary action. State is written as text, never shown
  by color alone: a session reads "Connected", "Connecting…" or "Connection lost".
- **Compact.** The connections, the tabs and a terminal of 120 columns fit together at
  1280×800, after the panels' gaps and borders (121 columns at the default 13px font, with the
  side panel open). Density comes from consistent heights and spacing, not from text smaller
  than 11px.
- **Quiet until needed.** Secondary actions appear on hover, focus or selection and are always
  reachable from the keyboard and the context menu. Advanced options start collapsed. Say
  things once.
- **Current.** The system font, one icon set with a light stroke, 6px corners on controls and
  8px on panels, thin themed scrollbars, short motion, and a dark theme designed on its own
  terms rather than inverted.

Start every change from the user's task and its consequences. Which host a terminal is
connected to, through which hops, whether its input goes to one session or to a group, and
whether an agent can use it must be clear at a glance.

## Tokens

Use tokens, never literals. Outside the two token blocks, neither `styles.css` nor a component
contains a color, a length, a radius, a shadow, a z-index or a duration. Nor does it use
`!important`, except in the `[hidden]` rule, which keeps a hidden element hidden whatever
display its classes give it. A value that is missing becomes a token named by its role, defined
for both themes in the same change (the scales are defined once, in `:root`). Percentages,
`fr`, the viewport's units, `0`, `auto` and the CSS-wide keywords are layout, not sizes, and
need no token.

Components never size anything with a number: an icon's size is a class (`icon`, `icon-lg`,
`icon-xl`) whose width and height are `--icon-*` tokens, and an inline `style` holds only
tokens (`var(--x)`), for the few values the page computes.

### Spacing

A 4px grid: `--space-2xs` 2px, `--space-xs` 4px, `--space-sm` 6px, `--space-md` 8px,
`--space-lg` 12px, `--space-xl` 16px, `--space-2xl` 24px, `--space-3xl` 32px. The 2px and 6px
steps are for the inside of dense controls (an icon and its label, a badge's padding). Related
things sit closer than unrelated ones: 4–8px inside a group, 12–16px between groups, 24px
between the sections of a page or dialog.

### Type

`--font-ui` is the system font (Segoe UI Variable, SF Pro, the desktop's font on Linux), with no
web fonts; `--font-code` is the monospace stack, the terminal's default too. Each size has a
matching line height, `--leading-xs` to `--leading-2xl`.

| Token | Size / line height | Used for |
|---|---|---|
| `--text-xs` | 11 / 16px | badges, captions, section labels |
| `--text-sm` | 12 / 16px | secondary text, field labels, hints, metadata, the status bar |
| `--text-md` | 13 / 18px | the default: controls, menus, the connections, tabs |
| `--text-lg` | 15 / 20px | dialog and panel titles, a region's empty state |
| `--text-xl` | 18 / 24px | page titles, such as Settings |
| `--text-2xl` | 24 / 32px | the welcome screen's title only |

- Two weights: 400 and 600. No 500, 700 or `bold`.
- Sentence case everywhere: titles, buttons, menu items, tabs and labels. Uppercase only for
  `--text-xs` section labels (600, `--tracking-label`).
- Monospace for terminal output, host names and addresses shown as code, fingerprints, paths in
  technical fields and commands; proportional for names in the connections, labels and prose.
- `font-variant-numeric: tabular-nums` for counts, durations, sizes and transfer progress.
- Prose (dialog descriptions, help text, empty states) uses `--leading-prose` and lines of at
  most `--measure-prose`.

### Color

Each role is defined for both themes:

| Role | Tokens | Rule |
|---|---|---|
| Surfaces | `--bg`, `--panel`, `--sidebar`, `--activity-bg` | flat; separate regions with a hairline or a change of surface, never both |
| Text | `--fg`, `--muted`, `--faint` | `--fg` and `--muted` reach 4.5:1 on every surface they appear on; a field's placeholder is `--muted` (an inherited value is one, SSH-359); `--faint` is for what is disabled, never for information |
| Lines | `--line`, `--line-strong`, `--line-field` | `--line` for dividers; `--line-strong` for secondary buttons, panes and tables; `--line-field` for the border of a field (an input, a select, the tree's filter, a color's swatch), which alone shows its shape: 3:1 on the panel, the side panel and the window (SSH-360) |
| Interaction | `--hover`, `--accent`, `--accent-soft`, `--accent-text` | hover is a neutral tint; a selected row or item is `--accent-soft` with `--fg` text, its secondary text too (`--muted` falls under 4.5:1 on the fill); only the primary button is filled with the accent |
| Status | `--success`, `--warning`, `--danger`, `--info`, each with `-soft` and `-fg` | always beside text or an icon; `-fg` text reaches 4.5:1 on `-soft` |
| Tones | `--tone-{neutral,green,blue,amber,red}`, each with `-soft` and `-fg` | SpelaionDB's fixed palette, for the kinds of things the app marks (a connection's environment type, shared with SpelaionDB): no free colors, no stripes |
| Terminal cursor | `--terminal-cursor` | the brand's lamp amber (ADR-002): the terminal's cursor and nothing else |
| Terminal | `--terminal-bg`, `--terminal-fg`, `--terminal-selection` | the terminal's surface, text and selection; xterm.js reads them when a terminal opens and when the theme changes |

- One accent, blue. Red is for destructive actions, errors and a changed host key; amber for
  pending or risky states; green for connected and completed. Never use a status color as
  decoration.
- In the dark theme raised surfaces are lighter than the base, text is off-white rather than
  pure white, and the accent and tones are lighter variants, each rechecked for contrast.

### Shape, depth and size

- Radius: `--radius-sm` 4px (badges, checkboxes, a segment), `--radius-md` 6px (buttons,
  inputs, tabs, list and menu items, a selected row), `--radius-panel` 8px (the workspace's
  panels) and `--radius-lg` 10px (menus, popovers, dialogs); dots and spinners are round
  (`--radius-round`). A control that sits flush in a list or bar has no radius
  (`border-radius: initial`).
- **The workspace is panels** (SpelaionDB's ADR-099 and ADR-106): the tab strip and each pane
  of a tab are panels on the window's `--bg`, `--space-sm` (6px) from the window's edges and
  from each other. A panel is `--panel` inside a `--hairline` border with `--radius-panel`.
  **The terminal is the raised panel**: it is what people came for, as SpelaionDB's results
  are, so a pane that holds a session has a `--line-strong` border and `--shadow-panel`, the
  only shadow in the workspace below the overlays; a server's files in a tab of their own are a
  `--line` panel without shadow. Every pane of a split is raised alike. The terminal's own
  colors, font and amber cursor do not change inside its panel, and the room around its rows
  shows the terminal's background, never xterm.js's own.
- Layers above the workspace cast a shadow: `--shadow-popover` for menus, popovers and
  tooltips, and `--shadow-dialog` for dialogs, with `--backdrop` behind modal ones. Inside a
  bar, the one other shadow is `--shadow-segment`, which lifts the chosen segment of a
  segmented control off its track. Cards and buttons have no shadow.
- **Selection is a soft fill**, never an accent edge: a selected row or item (the connections,
  the activity bar's open view, a server's files, the containers, the command palette,
  Settings' categories) is `--accent-soft` with `--radius-md`, inset 2–6px from its region's
  edges so the fill never touches them, and its text, secondary text included, is `--fg`.
  Hover is `--hover`, never the selection's fill. Keyboard focus stays the accent outline: it
  is not selection. Two accent lines are left, and neither is a selection: the focused pane of
  a split has its panel's border in `--accent` (where the keyboard goes), and a dragged tab's
  landing place is a 2px edge (`--edge`, as `--shadow-drop-before` and `--shadow-drop-after`).
- Lines are `--hairline` (1px); the focus ring is `--focus-ring` (2px).
- Heights: `--control-sm` 24px (icon buttons in toolbars, inline controls), `--control-md`
  28px (buttons, inputs and selects) and `--control-lg` 32px (welcome and empty-state
  actions). Rows in lists, trees and menus are `--row-h` (26px). Bars (the tab strip, the side
  panel's header, toolbars) are `--bar-h` (36px).
- The shell: the activity bar is `--activity-w` wide with `--activity-button-h` buttons; the
  side panel is `--sidebar-w` wide.
- Stacking order, lowest first: `--z-sticky`, `--z-dropdown`, `--z-dialog`, `--z-popover` (a
  menu opened from a dialog shows above it), `--z-toast`. A new layer is a token placed in this
  order. The order holds within the page, or within one dialog: an open modal dialog is above
  the whole page, whatever a z-index says, and nothing outside it can be clicked or focused.
  What must stay in reach then is drawn inside the dialog in front, as the agents' calls waiting
  for approval are (`src/approvalsPlace.ts`, SSH-351). They cover nothing of it: a dialog they
  would reach makes room, above them and scrolling, for as long as a call waits (SSH-375).

### Icons

- One outline set for the whole app: Lucide (`lucide-react`, ISC license) at 16px, 20px in the
  activity bar and 24px in an empty state, in `currentColor`, centered in a square target of at
  least 24px. Its stroke is 1.6 with round caps and joins (SpelaionDB's ADR-099): one constant,
  `--icon-stroke`, which the `.icon` class that `Icon` gives every icon applies over Lucide's
  own attributes (a number written in a component fails the build). An icon Lucide lacks is
  drawn on the same 24px grid and gets the same stroke.
- No text characters as icons (`+`, `×`, `⋯`, `▸`, `▾`): their size and weight change with
  the font and the system.
- Nothing in the interface is multicolored.
- An icon without visible text has an accessible name and a tooltip with its name and shortcut.
- Every icon goes through `Icon` (`components/Icons.tsx`), by a name that says what it means
  there (`connections`, `hideSidePanel`), never an import from `lucide-react` in a component:
  the set, its sizes and its stroke stay in one place, and only the icons listed there reach the
  bundle.

### Motion

`--duration-fast` (120ms) for hover, press and color changes; `--duration-overlay` (180ms) for
an overlay appearing (opacity, and a move of at most 4px); always with `--ease-out`. Never
animate terminal output, layout changes or anything while the user types. Under
`prefers-reduced-motion` only opacity changes remain. A spinner appears only after 300ms.

## The shell

The window is three columns: the activity bar, the side panel and the main region, whose top is
the tab strip over the sessions.

- **Activity bar.** One button per view of the side panel, a 20px icon with its name as
  accessible name and tooltip; the active view's button is pressed (`aria-pressed`) and marked
  by the soft fill, inset 4px from the bar's ends and 6px from its sides. Pressing the active
  one hides the side panel. MCP agents opens a full page instead (see "Full pages"): pressed
  again, it leaves for the connections. Settings sits at the bottom and opens the Settings dialog. The bar
  is a vertical toolbar (`role="toolbar"`) with one tab stop (SSH-210): the button last
  focused, else the open view's, else the first; ↑ ↓ Home End move within it, and Tab leaves it
  for the side panel.
- **Side panel.** A header (`--bar-h`) with the view's name as an uppercase section label and
  its actions at the right, the last of them "Hide side panel"; the view's content below. No
  line divides it from the workspace: the change of surface (`--sidebar` against `--bg`) does.
- **Title bar.** The window draws its own (SSH-235), across the top, `--titlebar-h` tall on
  `--titlebar-bg`, with a hairline under it; there is no menu bar on any system. It carries
  exactly two things: **Servers** at the left, a button that opens the page's menu of the
  pinned servers, the recent ones and the whole tree, each group apart (a folder is a submenu);
  and the search in the middle (`--titlebar-search-w`), a field-like button that opens the
  command palette and shows its shortcut. New connection is not there: it is the side panel's
  (SSH-271).
  On Windows and Linux the window has no system decorations and the bar ends in minimise,
  maximise or restore, and close: on Windows wide and flat (`--window-control-w`), the bar's
  height, close in `--window-close-bg` under the pointer; on Linux round, as GNOME's. On macOS
  the system's title bar is laid over the page with its title hidden: the traffic lights stay
  native at the left (`--traffic-lights-w` keeps their room) and there are no buttons of ours.
  Its empty space moves the window and a double click there maximises or restores it; resizing
  from the edges is the system's. A toolbar with one tab stop (← → Home End), and the first
  region Ctrl+F6 visits.
- **Side panel's servers at hand.** Above the tree, the pinned servers and the recent ones under
  their section labels, in the tree's rows (SSH-137); hidden while the filter has words, and
  absent while there is neither. They take at most half the panel's height (`--at-hand-max-h`) and
  always leave the tree four rows (`--tree-min-h`): more of them scroll inside, and ↑ ↓ Home End
  bring the selected one into sight (SSH-356).
- **Tab strip.** One tab per session or view (SSH-23). While a tab is open it is a panel
  (`--sidebar` inside a `--line` border, `--radius-panel`, 6px from the window's edges); while
  there is none it draws neither border nor surface, keeps its height so nothing moves when the
  first tab opens, and has no tablist (an empty tablist is a list of nothing to a screen
  reader). A tab's name keeps up to `--tab-name-max`: its environment type, input group and state
  stand beside it and make the tab wider, never the name shorter (SSH-371). The strip scrolls
  when the tabs do not fit: the tab that comes to the front is brought into sight, and stays there
  as its state makes it wider, as its keys move it and as the window narrows. The strip moves for
  nothing else: scrolled by hand, it stays (SSH-378, SSH-384). A banner over it (a newer version,
  SSH-76) is a soft fill at `--radius-panel` with the same 6px.
- **The workspace** holds the tab in front: each of its panes a panel (see "Shape, depth and
  size"), with 6px between two panes. That gap is the divider: transparent, the accent under
  the pointer, dragged to resize, and Alt+Shift+arrows resize the focused pane from the
  keyboard. What sits beside a session inside its pane (its server's files, its host's
  containers, its log) is part of that panel, set apart by a `--line`, not a panel of its own.
  With no tab open the workspace draws no border: the welcome screen stands on the window.
- **Empty regions** say what will be there and how to get it (see "Empty states").

## What a terminal adds

- A terminal's surface, text and palette are tokens like any other, defined for both themes;
  its cursor is `--terminal-cursor`, the brand's lamp amber, and no other element uses that
  color.
- A session's output never goes into React state, never through a component's text, and never
  through a translation: it goes from the core to the terminal (ADR-005).
- While a terminal has the focus, every key it can send is the terminal's. The app's shortcuts
  that a shell also uses (Ctrl+B, Ctrl+W, Ctrl+T…) do nothing there; a terminal's own menu and
  the command palette reach the same actions.
- Which session a terminal shows, its host and its state are written beside it as text. A
  session in an input group shows, as text and with a marker, that it is in a group and how many
  sessions the group has, in every window (ADR-009).
- Copy and paste follow each system (SSH-24): the system's paste (Ctrl+V, Ctrl+Shift+V, ⌘V)
  reaches the terminal as a paste; Ctrl+Shift+C copies, and on Windows Ctrl+C copies while text
  is selected and is the terminal's ^C otherwise, as Windows Terminal does; ⌘C on macOS. The
  right button opens the terminal's menu or pastes, the middle button pastes or does nothing,
  and selecting can copy, as Settings says.
- **A session weaker than it should be says so above its terminal**, in an amber banner with
  the unencrypted icon, for as long as its tab is open: legacy algorithms, named (ADR-019).
- **A paste of several lines asks first**, from the keys, the menu or a mouse button alike: the
  lines as they will be sent (12 at most, each cut to 200 characters, the rest counted) and
  Cancel with the focus. On a server whose environment type is guarded it says so and its
  button is danger. A single line pastes at once.
- A terminal that cannot keep its WebGL context falls back to the DOM renderer without saying
  anything is wrong; the renderer is also a setting (ADR-005).

## Components

- **Buttons.** *Primary* (filled with the accent; at most one per dialog, page or toolbar
  region), *secondary* (the default: panel with a `--line-strong` border), *ghost* (no border:
  toolbars, icon buttons, inline actions) and *danger* (filled red; only the button that
  confirms a destructive action). A label is a verb that names the result ("Delete connection",
  "Open session"), never "OK" or "Yes", and ends with "…" (one character) when it opens a
  dialog that asks for more.
- **Toolbars.** Ghost icon buttons grouped by task, groups separated by 12px or a single
  divider, never boxed. Text buttons only for the main action or where an icon would be
  ambiguous. The files panel's bar shows its tick boxes ("Hidden files", "Follow the terminal")
  as icon buttons only where their texts do not fit (SSH-380): pressed (`aria-pressed`), with the
  text as name and tooltip, and what is on has a line around it (`--shadow-pressed`), not only
  another color. Where its icon buttons do not fit either (a pane of a split), what is left out is
  in the menu of a "More" button (…) before "Hide files", never out of the pane (SSH-385): the path
  field keeps `--files-path-min-w`, "Hide files" is the first to have its place in the bar, then
  "Folder above" and the options, and the focus of a control that goes to the menu passes to "…".
- **Tabs** are chips (SpelaionDB's ADR-099): `--control-md` tall with `--radius-md`; the
  active one is `--panel` inside a `--line` border, the others have no surface (`--hover` under
  the pointer). Every tab keeps its border's width, so none moves when it becomes active. The
  close button shows on the active tab and on hover or focus. A tab's icon carries the same
  status dot as the tree's (see below): green while its session is connected, amber while it
  connects, none otherwise; its state is still written beside its name ("Connecting…",
  "Connection lost") and in its accessible name. A session being watched ("Tell me when it
  finishes", SSH-307) has a bell in `--muted` beside the name; what was told about one is a badge
  with the bell and its words (Finished, Gone quiet, Connection lost), one per tab, the gravest,
  until the person looks at it. When it says "Connection lost" the state is not written twice.
- **Split buttons.** The main action and the arrow that opens the other ways are one control
  (SpelaionDB's ADR-106): their two parts touch, divided by a hairline (`.split-button`; on a
  primary one the line is `--split-primary-line`). The side panel's New connection is one (SSH-196):
  filled, `--control-sm` tall, its arrow's menu holding Import from OpenSSH…, Import from PuTTY…, Import from WinSSHTerm… and Quick connect.
- **Splitters.** The app has one, `Splitter` (`components/Splitter.tsx`, `.splitter`): the 6px
  gap (`--space-sm`) between two panes, between a terminal and its files panel, and between the
  server's files and this computer's (SSH-266). Transparent, the accent under the pointer or the
  keyboard's focus, dragged to resize, a `separator` with its orientation and name. Where it
  takes the focus (the files panel's two) it says where it stands (`aria-valuenow`), the arrows
  along its axis move it a step and a double click puts back the default; neither side gets
  under its minimum (`--terminal-min-w`, `--files-list-min-w`). A list of files too narrow for
  its columns hides them from the right, Name the last one left (`--files-name-min-w`).
- **Segmented controls.** A choice among a few short, exclusive options is the app's one
  segmented control, `Segmented` (`.segment-control`), as SpelaionDB's: a radio group on a
  `--bg` track whose arrows, Home and End move the choice, the chosen option on `--panel` with
  `--shadow-segment`, the others in `--muted`. It replaces a select of two or three options
  (Settings' theme, side and cursor shape; the containers' Open in); a longer list stays a
  select.
- **Lists and trees** (the connections). 26px rows inset from the panel's edges, a 16px icon
  and the name in `--text-md`.
  The name comes first: badges and metadata sit on the right and only take the room the name
  leaves, each shown whole or not at all. Row actions show on hover, focus and selection, and
  are always in the context menu.
- **The connections are one tree** (SSH-196, SpelaionDB's ADR-099 and ADR-106). Under the
  header comes the filter, a field with its shortcut (Ctrl+Shift+E by default) inside it while
  it is empty; then personal folders, team folders and connections as rows of the same tree.
  A connection with a connected session shows a dot on the corner of its icon (`.status-dot`:
  `--status-dot` of `--success` in a `--status-dot-ring` of the surface under it); one with none
  shows no dot at all, no muted ring. Whether it is connected is read from the core's sessions
  (their state and the connection each was opened on, in any window), never rebuilt in the page,
  and said in words: the icon's accessible name and the row's tooltip say "Connected" or "Not
  connected". A team folder's state (not trusted, changes to review, out of reach: ADR-014) is
  worded on its row and never wraps out of sight: the folder's name gives way to it. A line at
  the bottom of the panel (`.tree-footer`) counts the open sessions. Quick connect's field shows
  over the tree only once it is chosen (New connection's arrow, or the palette); Escape clears
  it and then puts it away, and it goes once its session opens.
- **Badges.** Soft: the tone's `-soft` background and `-fg` text, `--text-xs` at 600,
  `--radius-sm`, 2px by 6px of padding, in sentence case. Production's badge is the only solid
  one (SpelaionDB's ADR-029): `--tone-*-solid` with `--tone-solid-text`, for the built-in type
  the core names `prod` (`badgeClass`), never for a name a file writes.
- **A session's environment type** (SSH-131, CONN-3): its name (a built-in type's in the
  interface's language, a file's own as written: ADR-027), as a badge of its tone, in its
  tab and in its pane's status line under the terminal, before the connection's name (SSH-268;
  a pane with no status line, such as one still opening or a server's files alone, writes it
  in its header), always as text: never told by color alone.
  With the settings (Terminal), a border of the tone around the pane (`--edge`, drawn over its
  edge; on by default) and a tint of it on the terminal's background (`TINT_SHARE` of the
  tone mixed into `--terminal-bg`, off by default). The tint keeps the text's contrast at 7:1
  or more in both themes, checked by `scripts/environment.test.mjs` against these tokens. A
  guarded type looks like any other of its tone: what makes it guarded is that it asks.
- **Forms.** Labels above their fields in `--text-sm`; help under the field in `--muted`; an
  error under the field in red with an icon, saying what is wrong and how to fix it, keeping
  what was typed. A compact technical control without a visible label has an accessible name.
  Group fields with a heading and space rather than boxes.
- **Dialogs** (SSH-197, SpelaionDB's ADR-100 point 4 and ADR-102): every modal and
  confirmation has the one frame `Dialog` draws (`.dialog-frame`): 400, 560 (a short form) or
  760px wide, `--radius-lg`, `--shadow-dialog` over `--backdrop`. Its header holds the
  `--text-lg` title, at most one muted sentence of context (`description`) and a close button at
  the top right that does what Escape does (it comes last in the DOM, so the first field or the
  safe choice keeps the focus). The body, 24px from the edges, scrolls; it is grouped by space,
  a 1px `--line` between groups (`DialogGroup`), never boxes or bordered fieldsets; a few
  exclusive options are the segmented control. Its `.dialog-actions` are the footer bar: the
  dialog's width, under a `--line` on `--panel`, kept in sight while the body scrolls, with a
  secondary path at the left as a text button (`.dialog-actions-start`, `--accent` on `--panel`)
  and Cancel then the action at the right. The connection editor and Settings keep their size
  (ADR-102 point 3); Settings keeps its own panel header.
- **The connection editor's tabs** (SSH-269): its sections (General, Authentication, Route,
  Terminal, Session, Files, Forwards, Tools, in that order) are a horizontal tab strip under the
  dialog's header, and it opens on General. Only the chosen tab's fields show; a section the
  protocol has no fields in has no tab (Telnet has no Authentication, Files or Forwards; a local
  shell only General, Terminal and Tools). The tabs are chips, as the workspace's (see "Tabs"),
  on one line, with no dots, counts or badges; a section where the server says nothing of its
  own says "Inherited or default values" in `--muted` at the top of its panel. The dialog keeps
  its height (`--editor-dialog-h`) whatever the tab: the strip stays under the header, the panel
  scrolls, and the footer stays at the bottom (`Dialog`'s `tabbed`). A save that finds a field
  to change shows that field's tab and puts the focus on it. The strip is a `tablist` with one
  tab stop, its tabs and panel linked by `aria-controls` and `aria-labelledby`. A security prompt (a host key, a team
  folder's review, a password) keeps every word, choice and default: only its frame is this one.
- **Settings** is a floating dialog, as in SpelaionDB (SSH-154): 760px wide over the backdrop, a
  header with its title and a close button, the categories in a list on the left and the chosen
  one on the right. Changes apply and save as they are made: there is no Save button. Escape and
  Ctrl+W close it; as with any dialog, the app's shortcuts do not act behind it. It opens on the
  category last shown, or on one a command or link asks for.
- **Full pages.** The app has one, the MCP agents page (SSH-299), as SpelaionDB has its MCP
  page; the keys and agents and the known hosts stay Settings' categories, and Settings stays a
  modal (SpelaionDB's ADR-102 point 3). A full page opens from the activity bar in place of the
  side panel and the workspace, which stays as it is behind it, and follows SpelaionDB's
  ADR-100 point 5 (`components/FullPage.tsx`): on `--panel`, a header with its `--text-xl`
  title, one sentence and its state at the right as a status chip with its dot; its sections as
  the segmented control; soft banners; its content in `--line` panels without shadow, each with
  a 40px header holding its title and at most one action. Opening or switching a tab leaves it,
  and so does its activity bar button pressed again, for the connections.
- **Menus.** `--radius-lg`, `--shadow-popover`, 4px of padding, 26px items with a
  `--radius-md` hover, shortcuts right-aligned in `--muted`, 1px separators; destructive items
  come last, in red. Items come in groups by task, the most used first. A menu is never taller
  than the window: it scrolls inside, the arrows keep the focused item in sight, and scrolling it
  closes its submenu (SSH-355). When its items or the window's size change while it is open, it
  stays inside, and the focused item keeps the focus and its place; when that item is gone, no
  other takes the focus: the menu has it until an arrow moves it (SSH-376). The focused item has the focus ring, drawn inside it; `--hover` is
  the pointer's only (SSH-358). A label that wraps makes its item taller. An option that is on or
  off is a `menuitemcheckbox` with a check mark before its label when it is on (SSH-385).
- **Empty states.** Centered in their region: an optional 24px icon in `--muted`, a one-line
  title, one sentence and at most one primary action. No illustrations.
- **The welcome screen** (SSH-197, SpelaionDB's ADR-100 point 3 and ADR-106 point 3) is the
  workspace with no tab open: a column of `--welcome-w` (520px) centered straight on the window,
  with no panel. The title in `--text-2xl`, one sentence, the welcome commands at
  `--control-lg` (New connection primary, then Quick connect and Open a team folder, each run as
  the palette runs it, with its keys inside the button when it has some) and one muted line of
  the palette's and the side panel's keys. It lists nothing: the app keeps no recent
  connections.
- **Scrollbars.** Thin and themed in every scrolling region: a transparent track and a thumb
  from a token that widens on hover. One global rule in `styles.css` draws them from the
  `--scrollbar-*` tokens; a region never sets its own `scrollbar-width` or `scrollbar-color`,
  which would turn that rule off in WebView2.

## Where actions live

Each action has one home, named the same wherever it appears (menu item, tooltip, button). A
toolbar or hover button is a shortcut to an action that is also in a menu, never its only way
in. A new action is added to this table in the same change.

| Place | What goes there | Today |
|---|---|---|
| Activity bar | the side panel's views; Settings at the bottom, which opens its dialog | Connections, Transfers (with the count of jobs still working), Forwards (with the count of forwards working), This machine's containers (only where Docker or Podman is on the PATH, SSH-183), Kubernetes (only where the settings' `kubectl` is found, SSH-101), MCP agents (the MCP agents page, a full page, SSH-299: right above Settings; with the count of agents' proposals of connections waiting, SSH-276, and then it opens on its Activity), Settings |
| This machine's containers (SSH-183) | each container of this machine's engine | Shell, Logs (each in a tab of its own), Start, Stop, Restart (each asked once); Ask again and Hide side panel in its header |
| A host's Kubernetes (SSH-100), beside a pane | one tree (SSH-262) of the host's `kubectl`: contexts, namespaces, pods (with their phase and workload), a pod's containers when it has several, each level asked when first expanded; a filter over it | a double click or Enter opens a pod's shell (or a container's); a pod's or a container's menu (right click, the menu key, Shift+F10): Shell, View logs, Files (in a pane beside or a tab, as Open in at the bottom says), and on a pod of a workload Open all pods of it (each running pod in a pane of one tab, one input group; asked first on a guarded server); Ask again and Close in its header. Opened from the tab's menu ("Kubernetes") or the palette |
| Kubernetes, the person's clusters (SSH-101), a view of the side panel | the same tree of the settings' `kubectl` | the same, each in a tab of its own, and Forward a port… in the menu (listed in Forwards, stopped there); Ask again and Hide side panel in its header. ↑ ↓ Home End move in the tree, → and ← open and close a level (or go to its first row and to its parent), the arrow down goes from the filter to the tree, Escape hides the view. It shows and opens: nothing edits, deletes or deploys |
| A pane's header | its input group's marker on every member (ADR-009); the environment type only for a pane with no status line. A pane with neither has no header, and its terminal starts at its top | the group's size, and how many are not connected; nothing to press |
| A pane's status line (SSH-264, SSH-268) | on the left its environment type's badge, then its connection's name; on the right the session's state and the key exchange padlock, and before them the server's CPU, memory and disk where the person turned them on (ADR-041; muted when paused or when there are none, why on hover). When short, the figures go first, whole, then the name is cut (an ellipsis, whole on hover), then the badge down to its first letters (`--status-badge-min`, whole on hover); the state keeps its room | nothing to press |
| The forwards view (SSH-68) | each forward | Stop; Clear stopped and failed in its header |
| The MCP agents page (SSH-299, SSH-261, SSH-64), a full page laid out as SpelaionDB's MCP page | its state (the last call recorded; with none, how many AI clients are set up), then Configuration, Activity and Security | Configuration: the AI clients (Claude Code, Claude Desktop, Codex), each with its file, its state and Install configuration or Update configuration (SSH-300: a dialog with the change to the file, its other values hidden; Cancel or Write the file), the chosen one's configuration with Copy, and the program clients run (a banner when the app runs from a temporary copy). Activity: the agents' calls waiting for approval (Refuse, Approve, or refuse and make every agent read-only, as the cards, with the time left) and their proposals of connections waiting (SSH-276: the client, when and how many; Review), then the recorded calls, as Events or Sessions (a segmented control in the panel's header, SSH-301). Events: a table, newest first (time, folder, server or cluster, container or pod, tool, request with its message, outcome, duration, client); search, Tool, Outcome and server or cluster; Refresh; how many the filters keep; Export CSV and Export JSON (a dialog with the file, and Browse…); Clear log… (SSH-317: every call, whatever the filters; one dialog with how many and from when to when, Cancel or Clear the log; the record of it stays as a row); Load more (200 at a time). Sessions: a table of the runs of the MCP server (client, start, last call, calls with those refused and failed); Show calls opens one's, and Show every call goes back. Security: what holds for every agent (read-only, asking before every write, the wait, the notification; saved at once, and turning one of the first two off asks as MCP-8 says); Agents may propose new connections (saved at once, off by default); each server's boxes on the server and in its containers, and each cluster entry's, grouped by folder, with its environment type (a guarded one asks twice); Find a server or a cluster |
| The review of an agents' proposal (SSH-276, ADR-035), from the MCP agents page's Activity | the connections an agent proposed, by folder, each with its box (ticked unless flagged), what it reaches, its type (sortable) and its flags; the flags summed at the top | the destination folder (renamed, or one of the person's own folders picked; the review is worked out again); Add the ticked, Refuse, Cancel. Nothing else changes what is added |
| The transfers panel (SSH-55) | each job of the queue | Pause, Resume, Try again (a failed one), Cancel; Clear finished in its header |
| A server's files (SSH-53), an entry or the folder | what acts on that entry, or on the folder | Open, Edit, Download, Rename…, Permissions…, Upload files… and Upload a folder… (SSH-357: the system's dialog, which chooses one or the other; into the folder whose menu it is, else into the one shown), New folder…, Refresh, Delete… |
| This computer's files beside a server's, an entry (right click, the menu key, Shift+F10) | that entry | Upload to … (SSH-357: into the folder the server's side shows) |
| A server's files with this computer's beside them, the panel's header (FILE-11) | the two folders shown | Compare the two folders…: a dialog with what differs, the direction, the deletions (off until ticked) and a box per entry; Synchronise |
| A server's files beside its terminal, the panel's header (SSH-277) | the panel itself | Hide files (×, at the right end, or in the bar's … menu in a pane too narrow for it (SSH-385); the same as the tab's menu's, and the focus goes back to the terminal). A server's files in a tab of their own close with the tab |
| A server's files beside a terminal, following it before its shell has said where it is (SSH-58) | the snippet that makes the shell report its directory | Copy; Add to my startup file (SSH-279: a server's own files only; a confirmation with the shell, which can be switched, the file and the exact text, then Add; the result inline under the snippet) |
| The side panel, over the tree | quick connect (SSH-38) | the field, once chosen: Enter opens a tab, Escape clears it and then puts it away |
| A quick connection's tab | that connection | Save connection… (the connection editor, filled with what was typed) |
| Side panel header | the view itself | Network profiles…, Open team folder…, New connection… (the primary action, a split button: its arrow's menu holds New folder… (SSH-304), Import from OpenSSH…, Import from PuTTY… and Import from WinSSHTerm…, SSH-167 and SSH-70: a preview and the report before anything is written, and Quick connect), Hide side panel; under it the tree's filter, with its shortcut |
| A server's editor | the server, and what it goes through | Test connection (saves first), Network profiles… in its Route tab; on one added from an agent's proposal, its line "Added from an agent's proposal on …" and Clear the mark (SSH-276; the tree's small mark goes with it) |
| A network profile's editor | that profile | Test connection (saves first), Delete… |
| A connection's menu (right click, the menu key, Shift+F10, or its row's "…") | what acts on that connection | Open, Open files (SSH-53), Start forwards (SSH-68), Pin or Unpin (SSH-137), Show or Hide CPU, memory and disk (ADR-041), Edit…, Duplicate, Move to…, Delete… |
| The side panel, above the tree (SSH-137) | the pinned and recent servers | Enter or a double click opens one (a team folder's server with changes to review shows the review first); its menu is the connection's |
| The title bar (SSH-235) | the window | Servers (the pinned servers, the recent ones and the whole tree; picking one opens it as the side panel does), the search (the command palette); on Windows and Linux minimise, maximise or restore, and close |
| A folder's menu in the tree | the folder | Expand or Collapse; Run a command on its servers… (SSH-139); Show or Hide CPU, memory and disk (ADR-041); New folder…, Edit defaults…, Rename…, Duplicate, Move to…, Delete… (SSH-304; not in a team folder the app may not save in). A team folder's own row has New folder… too |
| The servers chosen in the tree (SSH-230) | several servers at once: Ctrl+click (⌘ on macOS) adds or takes away one, Shift+click every server from the anchor; a plain click chooses one again | the menu of any of them: Open all as tabs, as a grid, as a grid typing into all |
| The tree itself | moving a server | drag a server onto a folder, or onto the tree's empty space for the top (the same as Move to…) |
| Tab strip | sessions and their tabs: a middle click closes, dragging reorders, dropping a tab outside its window moves it to a new one (SSH-41) | Close |
| A tab's menu (right click, the menu key, Shift+F10) | what acts on that tab | Rename…, Duplicate, Reconnect, Tell me when it finishes (SSH-307), Connection log (SSH-156), Split to the right, Split down, Tile panes (a split tab), Move to new window, Move to (each other window, by its title), Show files or Hide files (SSH-53), Close other tabs, Close. In a split tab, what is one session's is the focused pane's (SSH-389) |
| Settings' Known hosts | what the app trusts about servers (SSH-132) | Remove… a key or an authority of the app's own file, Add authority…; the person's and the team folders' files read-only |
| A changed or revoked key's error, in its tab | the line that blocks | Open known hosts… (searching for its host; never accepting the new key) |
| A split tab's panes (SSH-40) | the panes | drag a divider to resize; a click gives a pane the focus |
| A terminal's menu (right click, unless Settings makes it paste) | what acts on that terminal's view | Copy, Paste, Select all, Search… (SSH-49), Clear |
| A terminal's output | its links | Ctrl+click (⌘ on macOS) opens an http or https link in the system's browser |
| Settings' Color schemes | the schemes | Duplicate, a scheme's colors, Save scheme, Undo changes, Delete… |
| Settings' Highlighting (SSH-306) | the highlighting rules | a tick turns a rule on or off; Add rule, a rule's Edit and Delete… |
| The command bar (SSH-44), under the workspace | one line for the sessions ticked, in any window, without a group | a box per session; Send line (asks first, naming them, when a production server is ticked); Close the command bar |
| The snippet bar (SSH-73), above the workspace, when a snippet is pinned | the snippets pinned as buttons | a snippet's button sends it to the session in front (its dialog opens when it cannot go straight) |
| A snippet's dialog (SSH-73), from the palette | where one snippet goes | This session / Its input group / Sessions I choose; the line each session will get, or why none gets it (a value someone else wrote, SSH-245); Send (asks first, naming them, for a production server) |
| The command runner (SSH-139), from the palette or a folder's menu | one command on many servers | filter, Tick those shown, Untick all; a snippet; Review (each server's line, those that ask first apart; a value someone else wrote refuses the whole run, saying which and why); Run it (asks apart for those); a row's Output and Run again; Save; Stop; Close (its results are let go) |
| Settings' Snippets | the person's snippets | search; Add a snippet; a snippet's Edit and Delete…; Export, Import |

- An option of one connection belongs in its form, one of one session in that session's tab,
  one of the whole app in Settings.

### Shortcuts

- A shortcut goes to a frequent action, following VS Code for the shell and the tabs. A
  destructive shortcut opens the same confirmation as its menu item.
- **Every command is in the command palette** (Ctrl+Shift+P, SSH-47), with its keys. The
  commands and their default keys live in `src/keymap.ts`; the person changes them in Settings'
  Shortcuts, saved in `[shortcuts]` of `ssh/settings.toml`, so they survive a restart. Two
  commands never share keys, and the keys below that are not a command's (the panes', a
  list's) cannot be given to one.
- Keys are never in a translation: a text that mentions a key interpolates it (`{{shortcut}}`),
  written for the reader's system (`Ctrl+B`, `⌘B` on macOS), and a tooltip names the keys in
  force, not the defaults.
- Handlers accept Ctrl or Cmd (`ctrlKey || metaKey`). Ctrl+Alt is AltGr on Windows: match
  `e.key`, so a key that AltGr turns into a character never fires the shortcut.
- Written with modifiers in the order Ctrl, Shift, Alt and keys as printed on the keyboard.
  Buttons show it in the tooltip, `Label (Shortcut)`.
- **A focused terminal keeps the keys a shell reads**: Ctrl and a letter, a digit or a sign a
  shell reads, Ctrl with Home, End, PageUp, PageDown or an arrow, and Alt with a key. A command
  with such keys acts only outside a terminal, as Settings' Shortcuts says; Ctrl+Shift keys,
  function keys and Ctrl+, act in a terminal too (`isShellKey`). A shortcut always has Ctrl or
  Alt, or is a function key: never what a person types.
- A new shortcut is added to this map in the same change.

| Where | Keys |
|---|---|
| Anywhere, a terminal focused or not (the person can change them) | Ctrl+Shift+P the command palette; F11 full screen; Ctrl+, open Settings; Ctrl+Shift+Y open or leave the MCP agents page (SSH-261, SSH-299); Ctrl+Shift+N a new, empty window; Ctrl+Shift+M move the focused pane (the tab, when it is not split) to a new window, its session kept (SSH-41, SSH-179); Ctrl+Shift+E the connections' filter (the side panel shows them if it showed something else); Ctrl+F6 and Ctrl+Shift+F6 the next and previous region (SSH-209: the title bar, the activity bar, the side panel or the MCP agents page, the tab strip or the welcome screen, then the focused pane's terminal, files, this computer's files, containers or Kubernetes, and the agents' calls waiting for approval while there is one (SSH-351), around the ends; each region takes the focus back where it had it last; while a dialog is open, Settings too, only between it and those calls). Not F6: a focused terminal keeps the plain function keys for its programs (Midnight Commander's Move, htop's sort), and that matters more than matching VS Code and the browsers. F6 can be chosen in Settings' Shortcuts |
| Anywhere but a focused terminal (the person can change them) | Ctrl+B hide the side panel, or bring it back; Ctrl+W close the tab in front (asking first when its session is live); Ctrl+PageDown and Ctrl+PageUp the next and previous tab |
| Commands with no keys by default, in the palette | New connection, Quick connect, Servers menu (it opens the title bar's Servers menu), Open a team folder, Network profiles, Import from OpenSSH, Import from PuTTY, Import from WinSSHTerm, Rename, Duplicate and Reconnect the tab, Tell me when the session finishes, Tile the panes, Keys and agents, Known hosts, Show or hide the server's files, Show or hide the transfers, Show or hide the forwards, Show or hide this machine's containers (only where it has an engine), New local shell, Local shell beside the pane, Show or hide the command bar, Run a command on several servers (each can be given keys); Search the scrollback, with the terminal's own Ctrl+Shift+F (⌘F), which no command can take |
| The command palette | before anything is typed, the pinned and recent servers first (SSH-137); type to filter the commands by words; ↑ ↓ select; Enter runs or opens; Escape closes. An entry stays selected as others come and go, and when it is gone nothing is until an arrow or the pointer selects, so Enter never runs another (SSH-377) |
| The command bar's line | Enter sends it to the sessions ticked; ↑ ↓ the lines sent before (never sent on their own); Escape closes the bar |
| The pinned and recent servers, focused | ↑ ↓ Home End select; Enter (or a double click) opens; the menu key or Shift+F10 the server's menu |
| Settings' Shortcuts | Change… then the new keys (Escape cancels); No shortcut; Default |
| The activity bar, focused (SSH-210) | ↑ ↓ the next and previous button, around the ends; Home End the first and last; Enter or Space presses it; Tab goes on to the side panel |
| The connection editor's tabs, focused (SSH-269) | ← → choose the next and previous tab, around the ends; Home End the first and last; Tab goes on to the tab's first field |
| Settings' categories, focused (SSH-210) | ↑ ↓ choose the next and previous category, around the ends; Home End the first and last; Tab goes on to the category's first field |
| Any dialog | Escape closes the one in front; the app's shortcuts, the panes' keys and the snippets' keys do nothing while one is open (SSH-379), except Ctrl+F6 and Ctrl+Shift+F6 while an agent's call waits for approval |
| The Settings dialog | the keys of "Close the tab" close it too |
| A split tab, a terminal focused or not (Windows Terminal's keys) | Alt+Shift+Plus split to the right, Alt+Shift+Minus split down; Alt+arrows move the focus; Alt+Shift+arrows resize; Ctrl+Alt+arrows swap with the pane on that side; Ctrl+Shift+Enter the focused pane fills the tab, or goes back; Ctrl+Shift+W closes the focused pane (asking first when its session is live); Ctrl+Shift+K shows the focused pane's host's containers beside it, or hides them |
| A file list, focused (a server's, a container's or a pod's) | ↑ ↓ Page Up Page Down Home End select; typing a name's first letters selects the first entry that starts with them (FILE-2: letters within about a second make one prefix, the same letter again goes to the next entry with it, around the end; never in a text field); Enter opens a folder; Backspace the folder above; F2 rename; Delete delete, after its question; F4 edit; F5 refresh; Ctrl+U (⌘U) upload files into the folder shown; Ctrl+Shift+N new folder; Ctrl+. hidden files; the menu key or Shift+F10 the entry's menu |
| This computer's file list, focused | ↑ ↓ Page Up Page Down Home End select; typing selects as in a server's list; Enter opens a folder; Backspace the folder above; F5 refresh; the menu key or Shift+F10 the entry's menu |
| The list of two compared folders, focused (FILE-11) | ↑ ↓ Page Up Page Down Home End select; Space leaves the entry out, with what is in it, or takes it back |
| The containers' panel, a host's or this machine's | ↑ ↓ Home End select; Enter opens the selected container's shell; ↓ from the filter goes into the list; Escape closes the panel |
| The Kubernetes tree, a host's or the person's (SSH-262) | ↑ ↓ Home End select; → opens a context, a namespace or a pod of several containers, then goes into it; ← closes it, or goes to the row above; Enter (or a double click) opens a pod's or a container's shell, or opens and closes a context or a namespace; the menu key or Shift+F10 a pod's or a container's menu; ↓ from the filter goes into the tree; Escape closes the panel |
| A focused terminal | every key is the terminal's, except the split panes' keys above, Ctrl+Shift+F (⌘F) search the scrollback, Ctrl+Shift+C copy (Windows: also Ctrl+C while text is selected; macOS: ⌘C) and the system's paste, which asks first for several lines |
| The tab strip, focused | ← → the next and previous tab; Shift+← → move the tab; Home End the first and last |
| The connection tree, focused | ↑ ↓ Home End select; → opens a folder, then goes into it; ← closes it, or goes to the folder above; Enter (or a double click) opens a server, or opens and closes a folder; F2 edit, or rename a folder; Delete delete, after its confirmation; the menu key or Shift+F10 the row's menu; Escape cancels a drag; Shift+↑ ↓ Home End choose every server from the anchor (SSH-230); Ctrl+↑ ↓ Home End (⌘ on macOS) move without changing what is chosen; Ctrl+Space adds or takes away the server in focus |
| A splitter, focused (beside a terminal's files, and between the two lists of files: SSH-266) | ← → move it a step (a twentieth of the room); a double click puts back the default |
| A server's files, focused (SSH-53) | ↑ ↓ Page Up Page Down Home End select; Enter opens a folder; Backspace the folder above; F2 rename; Delete delete, after its confirmation; F5 refresh; Ctrl+U (⌘U) upload files into the folder shown; Ctrl+Shift+N new folder; Ctrl+. hidden files; the menu key or Shift+F10 the entry's menu |
| The tree's filter | Enter opens the selected match, else the first; ↓ goes into the tree; Escape clears it |

## Dialogs and confirmations

- **A modal dialog** asks something the work cannot go on without (a password, a passphrase, a
  host's key, a keyboard-interactive question), confirms what loses data or reaches others, or
  holds a short form. Questions come from the core's `Interaction` and belong to the window that
  asked (ADR-007).
- **A changed host key is a blocking error**, never a confirmation: it names the file and line
  of the old key and has no button that accepts the new one; the user removes the old key
  deliberately (ADR-007).
- **Inline feedback** reports the result of an action where it was taken. There are no toasts,
  and no dialog only to say something worked.
- **A banner** (`role="status"` or `alert`) holds a state of a whole region until it is resolved
  or dismissed.
- **A red banner is only for what failed.** A note or a notice that only informs has
  `banner-info`: `--info-fg` on `--info-soft`, the `info` icon and `role="status"` (SSH-406,
  SSH-408).

A confirmation reads:

- **Title:** a question that names the action and the target when it is short: "Delete
  connection?", "Close 3 sessions?".
- **Body:** what will happen and to what, who else is affected ("your team will lose it too when
  you commit the change"), and what is lost and what is not.
- **Buttons:** Cancel first, the action last, named by what it does ("Close sessions"). Never OK,
  Yes, No or Confirm. Only the button that loses data or cannot be undone is danger.
- **Keyboard:** the safe choice has the focus in a destructive confirmation; Escape is the safe
  choice.
- **Never decide a safeguard in React**: dialogs show what the core decided.

## Errors, empty and disabled states

Loading, empty, populated, disabled, success and error are all states to design.

- **Wording:** "Could not *action*: *detail*" (`Could not connect to db-1: …`), the detail as the
  core gave it, naming the hop counted from 1 when there are several, never reworded or dropped.
  The core's and the configuration's details come as types with their values, which the page
  words in the interface's language (`src/problems.ts` for a file that does not load); only what
  a server, the system or another program said stays in its own words.
  Then, when it is not obvious, what to do: "Reconnect: nothing you typed is sent again."
- **Next to the cause:** under the field for validation; inside the dialog, above its buttons,
  for a dialog's action; in the session's tab for a session. A lost connection shows "Connection
  lost" with Reconnect; nothing reconnects on its own.
- Never only in a tooltip, a color or the console.
- **Disabled actions** say why when it is not obvious, in their tooltip or a note.
- **Empty states** say what is missing and how to get it. Nothing yet and nothing matching are
  different texts, and loading is its own state, so an empty state never shows while data is
  coming.

## Long operations

Connecting through hops, transfers and listing a remote folder follow the same rules:

- **Start:** a status text at once ("Connecting…", "Listing /var/log…"); a spinner, if any, only
  after 300ms.
- **Progress:** what is really known, never an invented percentage: the hop being reached, bytes
  sent of the total.
- **Cancel:** what reaches a server or writes a file can be cancelled from where it started; the
  UI shows what the core reports, not what it assumes.
- **Meanwhile:** the rest of the app stays usable.

## Layout, keyboard and language

- Test the normal desktop layout and the minimum window size (900×600), including the side
  panel open and long names. Important controls must remain reachable.
- Prefer native controls and semantic HTML. Interactive elements need accessible names, a
  logical tab order and keyboard behavior matching their role.
- Keyboard focus is a `--focus-ring` `--accent` outline with a matching offset (inset in dense
  bars) on every focusable element. A box that scrolls keeps `--focus-ring-room` at its edges
  (`scroll-padding`), so the ring of what the focus brings in is seen whole (SSH-369); a page
  with text fields also has `showWholeField` (`src/wholeField.ts`), as WebKitGTK brings in only
  their text. Never rely on hover alone.
- **The focus goes back where it was** (SSH-79): a dialog, the palette or Settings, once
  closed, gives it back to what had it before (the terminal the person was typing in, the
  button that opened it), unless a command it ran focused something on purpose. `Dialog` does
  it for every dialog; a menu gives it back to its row or button. The one exception is an
  agent's call waiting for approval: the key that closed the dialog could answer it (SSH-351).
- **One tab stop per group of controls** (SSH-210): a toolbar, a tablist, a list or a tree is
  entered and left with one Tab, and its own keys move within it. The activity bar, Settings'
  categories, the tab strip, the connection tree, the containers' list and the segmented
  control are such groups; a new toolbar or tablist takes the arrows, Home and End from
  `src/roving.ts`.
- **A focused terminal keeps Tab** for the shell. The keyboard leaves it, and comes back to it,
  with Ctrl+F6 and Ctrl+Shift+F6, which move the focus from region to region (SSH-209), or
  through a command's keys: Ctrl+Shift+E (the connections' filter, from which Tab goes on to the
  tree, the tab strip and the pane), Ctrl+Shift+P or Ctrl+,.
- Respect reduced motion. Do not use color as the sole indicator of status or risk.
- **Every text of the interface has a key in English and Spanish** (PLAT-3), under
  `apps/desktop/src/locales/{en,es}/`, one file per namespace. No text is written in a
  component, in CSS or in a Tauri command's message meant for the page. The language is the
  settings' choice (Settings, Appearance): the system's by default (the first of its languages
  that the app has, or English), English or Spanish, applied at once in every window. A
  language's own name is written in that language in the choice ("English", "Español"). What
  the core and the configuration report is worded from its type and values, never shown as
  their English sentence (SSH-153): a session that did not connect and a connection test's
  failed part (`FailureKindItem`), a file that does not load (`FileProblemItem`), a refused
  save, move or delete (`RefusalItem`). Only what a server or the system said stays in its own
  words, inside a sentence of ours; a `detail` not typed yet is shown as given. Allow for longer
  translations: Spanish runs about a third longer.
- **A text that counts reads well with 0, 1 and 2, in both languages.** Put the number after a colon
  where it reads well ("Entries: 1 · connection 2"), above all with two numbers or more: nothing has
  to agree with it. Elsewhere use a pair of keys, `…One` and `…Many`, chosen by `countedKey`
  (`src/counted.ts`): "Import 1 server", "Import 2 servers". Either way it goes in
  `scripts/counted.test.mjs`. i18next's own plurals are not used: the numbers reach a text already
  written in the interface's language.

### Words in Spanish

Each thing has one word in the Spanish texts, and the build refuses the others:

| In English | In Spanish | Not |
|---|---|---|
| personal folder (the app's) | carpeta personal | |
| home folder, home directory (the person's) | carpeta de usuario | carpeta personal, carpeta de inicio, directorio personal |
| start directory (a session's) | directorio de inicio | |
| file | archivo | fichero |
| passphrase | frase de paso | frase de contraseña |
| forward | reenvío, reenviar | redirección, redirigir |
| command | comando | orden, which is only a sequence: "en este orden" |
| shell | la shell | el shell, intérprete |
| terminal | el terminal | la terminal |
| computer, machine | equipo | ordenador |
| delete | eliminar | borrar |
| post-quantum | poscuántica | post-cuántica |
| tile, grid | cuadrícula | mosaico |

## Checks in the build

`npm run build` in `apps/desktop` runs, before the type check and the bundle:

- `scripts/check-i18n.mjs`: the same namespaces, keys and `{{placeholders}}` in English and
  Spanish, no empty text, and every literal key the code asks for (`t("a.b")`) exists. Removing
  one Spanish key fails the build.
- `scripts/check-spanish-words.mjs`: no Spanish text uses a word of the last column of "Words in
  Spanish" (SSH-364). "Orden" and "carpeta personal" are right in their own sense, so only the
  phrases that give them the other one are refused ("la orden", "~ es tu carpeta personal").
- `scripts/check-text-values.mjs`: no text is given an object for a `{{placeholder}}`, which it
  would show as "[object Object]" (SSH-352): TypeScript lets it through.
- `scripts/check-ui-text.mjs`: no words between JSX tags, no string written as a JSX child and no
  string literal in an attribute a person reads or hears (`title`, `aria-label`, `placeholder`,
  `alt`…).
- `scripts/check-ui-tokens.mjs`: no color, length, radius, shadow, z-index, duration, weight other
  than 400 and 600, or `!important` outside the token blocks, and no color, length, numeric size
  or literal inline style in a component.
- `node --test`: the checks' own tests and the page's logic that needs no window. Among them
  `scripts/contrast.test.mjs` reads the tokens of both themes and checks the soft selection over
  every surface it sits on (`--fg` and `--danger-fg` at 4.5:1, a `--muted` icon at 3:1), the
  tabs' and segments' text, and the focused pane's border; and that no accent-edge selection
  token comes back.

The smoke test adds, on the welcome screen, the connection editor, the server's key prompt, a
connected session and Settings (`smoke/a11y.mjs`, SSH-79): every control a person can reach has
a name, and every text reaches 4.5:1 (3:1 when large) on what it is drawn on.

## App icon

The icon is SpelaionSSH's mark from the brand repository (`logos/spelaionssh-light.svg`): the σ
of σπήλαιον with its bar cut into the teeth of a key, and the caver's lamp inside its ring, on
the limestone tile. Its sources are copies of the brand's files in `apps/desktop/src-tauri/icons`:
`icon.svg` (`logos/spelaionssh-light.svg`) for every size, and `icon-16.svg` and `icon-24.svg`
(`logos/spelaionssh-16.svg` and `-24.svg`), the mark drawn again on the pixel grid for the two
sizes where the scaled-down one blurs. Change the brand's first, copy it, and run
`npm run icons`: it generates every size from `icon.svg` with `tauri icon`, then puts the two
small drawings into `icon.ico` in place of the scaled-down images, as SpelaionDB's does. `icon.ico`
is also the Windows installer's and uninstaller's icon (`bundle.windows.nsis` in
`tauri.conf.json`). Look at the result at 100%, 125%, 150% and 200% before committing it.

## Verification

For each UI change:

1. Run `npm run build` in `apps/desktop` and focused tests for changed behavior.
2. Inspect the real Tauri app, not just the source, in light and dark themes, in English and
   Spanish, and at a normal and the minimum window size. Put screenshots of both themes in the
   pull request.
3. Check every color you add or change against its real backgrounds in both themes: 4.5:1 for
   text; 3:1 for icons, focus outlines and any border that alone shows a control's shape or
   state.
4. Exercise keyboard focus, resizing, menus and dialogs.
5. Run the smoke test: `npm run smoke:build`, then `npm run smoke` with testing/docker up
   (`apps/desktop/smoke/run.mjs` says how).

To see the other theme or language without changing the system's, start the app with WebView2's
switches (Windows), for example in PowerShell:

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--lang=es --blink-settings=preferredColorScheme=0"
```

`preferredColorScheme=0` is dark and `1` light; `--lang` chooses the language the page sees.

Before committing, check that:

- each surface has at most one primary button, and no text character stands in for an icon;
- every action shown only on hover is also reachable from the keyboard and a context menu;
- a new action sits where "Where actions live" puts it, and a new shortcut is in the map;
- confirmations, errors and long operations read and behave as their sections say;
- both themes and both languages were inspected, and anything that could not be checked is
  reported.
