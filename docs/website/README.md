# SpelaionSSH's pictures for the website

`ssh/screenshot-light.png` and `ssh/screenshot-dark.png` are the window in each theme, made by
`apps/desktop/smoke/guide-shots.mjs` with the guide's images. The website
([spelaion.dev](https://spelaion.dev)) shows them on its home page and on `/ssh/`, in the
visitor's theme.

The page itself, its text included, lives in the website's repository,
[`spelaion-dev.github.io`](https://github.com/spelaion-dev/spelaion-dev.github.io), in
`ssh/index.html`: change it there when the app changes what it does. Its workflow
`Sync SpelaionSSH` copies these two pictures from each new release every day, so they reach the
website once a release carries them. Nothing here deploys anything.

- Keep the names and the folder: the workflow reads `docs/website/ssh/screenshot-light.png` and
  `docs/website/ssh/screenshot-dark.png` at the release's tag.
- They are 1280×800, the window the UI guidelines design for.
