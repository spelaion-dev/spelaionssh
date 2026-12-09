# SpelaionSSH's page on the website

`ssh/` is SpelaionSSH's page for [spelaion.dev](https://spelaion.dev), to be served at
`https://spelaion.dev/ssh/`. The website is its own repository (`spelaion-dev.github.io`): plain
HTML and CSS, no build step, served by GitHub Pages. This page is written here so that it
changes with the app and is reviewed with it. It is published only by the owner, by copying
the `ssh/` folder into that repository; nothing here deploys it.

- `ssh/index.html` uses the home page's look (its colors, type and cards), so the two read as
  one site, and links back to it. It names only what the app does today: check it against
  `README.md`'s "Status" before publishing.
- The download button asks GitHub's API for SpelaionSSH's latest release and offers the
  installer for the visitor's system, by the names in `docs/releasing.md`; without JavaScript
  it opens the latest release's page.
- `ssh/screenshot-light.png` and `ssh/screenshot-dark.png` are the window in each theme, made by
  `apps/desktop/smoke/guide-shots.mjs` with the guide's images; the page shows the one of the
  visitor's theme.
- `ssh/icon.svg` is a copy of the app's icon (`apps/desktop/src-tauri/icons/icon.svg`).
- When the home page lists SpelaionSSH as available, its card links to `/ssh/`.
