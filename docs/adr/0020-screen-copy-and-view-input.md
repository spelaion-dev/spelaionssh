# ADR-020: The core keeps each session's screen; one view at a time speaks to the program

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by the owner:** 2026-12-02, in chat with the coordinator, on the recommendations
  of experiment 3 (SSH-142): "Me parece bien todo lo que recomiendas" ("everything you
  recommend is fine by me").
- **Supersedes in part:** ADR-005 (that the core never parses escape sequences, and that a
  screen is rebuilt from the buffer of recent output alone) and ADR-004 (what a view that
  attaches receives)

## Context
ADR-004 moves sessions between windows by detaching one view and attaching another; ADR-005
rebuilds the new view's screen by replaying the core's buffer of recent output (1 MiB by
default), and says the core never parses escape sequences in the first releases. Experiment 3
(ADR-004's "Phase 0 evidence", `spikes/windows/`) found two things that decision does not
handle:

- **The replay is exact only while the buffer holds the program's start.** A shell, vim and
  htop just started came out identical, cell by cell. Once htop had written more than the
  buffer, the moved view was on the normal screen instead of the alternate one, a quarter of
  its rows wrong until htop redrew them, and when htop quit the shell's screen was not behind
  it. A copy of the screen kept in the core by a terminal parser (the `vt100` crate) rebuilt
  every case exactly in under 5 KB. Replaying the buffer and then drawing that copy on top
  gave the exact screen and, while the buffer had not wrapped, the history too.
- **Not everything a view sends was typed.** xterm.js answers a program's queries (cursor
  position, device attributes, OSC 10 and 11 colors, DECRQM) and reports focus through the
  same input as keys. Every attached view answers, and a view rebuilt from a replay answers
  every replayed query again: 98 such inputs in a run in which nobody typed. Let through,
  they reached vim as keys and destroyed what had been typed in it. Hearing only the view
  attached last, and nothing a view sent while drawing its rebuilt screen, kept vim intact.

## Decision
**The core keeps a copy of each session's screen.**
- Each session's actor feeds every byte of its output to a terminal parser of its own (the
  `vt100` crate, as in the experiment), at the session's size, resized when the session is
  and never apart from it. It keeps the visible screen, both the normal one and the alternate
  one, the cursor and the input modes (application keys, bracketed paste, mouse reporting).
  It keeps no history of its own.
- The copy is read, never written to by anyone but the session's output, and it does not
  change the output: views still receive the raw bytes, and the stream is still one stream
  counted from 0 (ADR-005).

**A view that attaches is rebuilt from the copy.** It receives, in this order:
1. the recent output the core still holds, replayed as it was, for the history its
   scrollback shows;
2. the core's copy drawn on top: attributes reset, the normal screen, then the alternate
   one if a program is on it, the cursor and the modes;
3. the live stream, from the offset at which the copy was taken.

The buffer of recent output stays, for what only it gives: the history of a view that
attaches (as far back as it reaches), and the output of a session that has no view at the
moment (ADR-005's backpressure). It no longer has to rebuild the screen by itself.

**One view at a time speaks to the program.**
- Of the views attached to a session, one is its **speaking view**: the one attached last,
  and afterwards the one the person last focused (the page tells the core when a view takes
  the focus). When the speaking view detaches, the view attached last among those still
  attached becomes the speaking view, until the person focuses another one. Input from any
  other view of the session is dropped: it can only be a terminal answering a query, or a
  focus report, meant for someone else.
- **Nothing a view sends while it draws its rebuilt screen reaches the program.** The core
  knows when the rebuild is drawn from the acknowledgements ADR-005 already has: the view
  acknowledges the offset at which its live stream starts once it has drawn everything
  before it.
- The page forwards every input of a terminal to the core, marked with its view, and decides
  nothing: it cannot tell an answer from a key, and must not try. Input from the command bar
  and from agents (`InputOrigin::CommandBar`, `InputOrigin::Agent`) is not a view's and is not
  affected.

## Consequences
- The core parses escape sequences, to keep the copy and for nothing else. That an agent can
  read a screen through it (ADR-011's "an agent reading an interactive screen would need a
  parser in the core") is now possible but not decided: reading a screen through MCP still
  needs its own decision.
- Every byte of output is parsed twice, by the core and by xterm.js. The parser's cost in a
  100 MB flood was not measured; the item that builds the copy (SSH-143) measures it against
  PERF-6.
- Memory per session gains the copy: two screens of cells, no history, small next to the
  buffer of recent output and to xterm.js's scrollback (PERF-4).
- `vt100` writes out only the active screen. Keeping and writing the normal screen behind
  the alternate one (so the shell is back when a full-screen program quits) needs a change
  to it or another parser (`alacritty_terminal` keeps both); SSH-143 chooses, without
  changing this decision. The input rule is SSH-144.
- A rebuild still replays up to the whole buffer, so the program's queries in it are answered
  again by the new view: the second rule is what makes that harmless.
- ADR-009 repeats a view's input to the session's input group. A terminal's answer from the
  speaking view of one member is repeated to the others like a key, and the page cannot tell
  it apart. That is not settled here (SSH-145).

## Revisit if
The copy cannot keep up with a flood without breaking PERF-6, or a program the person uses
shows on a rebuilt view differently from a view that watched it all along.
