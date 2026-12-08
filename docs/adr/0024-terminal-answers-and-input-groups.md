# ADR-024: An input group repeats what the person typed, not a terminal's answers

- **Status:** Accepted
- **Date:** 2026-12-03
- **Accepted by the owner:** 2026-12-08, in chat
- **Amends:** ADR-009 (what a group repeats)
- **Builds on:** ADR-020 (the core's copy of each screen; one view at a time speaks to the
  program)

## Context
ADR-009 says that input written to a member of an input group is written to every member. A
view's input is not only what the person types, though. xterm.js answers the program's
queries through the same input as keys:

- cursor position (`CSI 6 n`, answered `CSI row ; col R`);
- status, device attributes, modes (DECRQM), colors (`OSC 10/11 ; ?`) and the window's size;
- focus reports, while the program has them on (mode 1004).

ADR-020 lets only a session's speaking view reach its program, but leaves groups open (its
consequences point here, SSH-145). Repeated to a group, one member's answer reaches every
other program as typed text, while each of those programs gets its own answer from its own
view as well.

It is not rare:

- **BusyBox's `ash` asks for the cursor at every prompt.** Captured from BusyBox 1.37 in
  testing/docker, its prompt is `/ # ` followed by `CSI 6 n`. Its `vi` asks the same way, to
  learn the screen's size.
- **Experiment 3 recorded these answers on its own**, with nobody typing, in
  `spikes/windows/results/windows-naive-answers.md`.

In a group of BusyBox hosts, every prompt would type `^[[3;5R` into every other host's
command line.

The page cannot tell them apart, and ADR-020 forbids it to try:

- xterm.js knows internally which data was typed (`triggerDataEvent(data, wasUserInput)`),
  but its public `onData` does not say so;
- `onKey` misses pastes and input methods.

The bytes alone do not tell them apart either:

- a modified F3 is `CSI 1 ; m R` (`Keyboard.ts`), the same bytes as a cursor position report
  of row 1, column m;
- everything else xterm.js answers has a form no key produces.

## Options
1. **The page marks real key presses**, and the core repeats only those. This goes against
   ADR-020's rule that the page decides nothing. It depends on xterm.js's internals, or on
   pairing `onKey` with `onData`, which pastes and input methods break.
2. **The core drops from the group every input that has the form of an answer.** This is
   simple, but it keeps every modified F3 from the group in silence. In the spike, that rule
   was wrong 6 times out of 27 inputs: every Shift+F3 and Ctrl+F3.
3. **The core drops from the group the answers the program is waiting for.** The core
   already parses every byte of output (ADR-020). Its parser (`vt100` 0.16) hands each query
   to a callback, and tracks mode 1004 the same way. So the core knows what each session's
   program has asked and not been answered yet.
   - An input is an answer only if it has the form of one of those answers.
   - Otherwise it is typed, and it is repeated.

   In the spike this was right for every input of the real BusyBox outputs, and in a
   full-screen program's start written by hand:
   - attributes, a color, a mode, the size, focus;
   - Escape, the arrows, F3 with modifiers, a paste holding an answer's bytes.
4. **As 3, and a cursor position report must also name the copy's cursor.** This narrows the
   one case 3 cannot tell. But it makes every cursor answer depend on `vt100` and xterm.js
   agreeing on where the cursor is. Where they disagree (the last column, wide characters),
   every such answer would be repeated to the group: the harm this decision removes, made
   systematic.
5. **Accept it and document it.** This leaves groups of BusyBox hosts unusable, and vim's
   start queries typed into the other members.
6. **The core answers the queries itself** from its copy, and drops every view's answers.
   But the core does not know what xterm.js would say: the theme's colors, its attributes.
   And it would answer for a view the person may not see.

## Decision
**Option 3.** Applied by the core, where an input group repeats a view's input:

- Each session's actor notes, from its copy's parser, every query its program asks:
  - cursor position, normal and extended;
  - status, primary and secondary device attributes, DECRQM;
  - OSC 4, 10, 11 and 12 with `?`;
  - the text area's size and the window's size in pixels.

  It counts them by kind until each is answered, and it notes whether focus reports are on.
- An input from the speaking view (`InputOrigin::View`) is an **answer** when, whole, it has
  the form xterm.js gives an answer of a kind the program is waiting for. It counts as that
  answer. A focus report is an answer while focus reports are on.
- **An answer goes to its own session only, never to the group.** Everything else from the
  view is typed, and the group repeats it as ADR-009 says.
- What the program is waiting for is forgotten when a view attaches or the speaking view
  changes. ADR-020 already drops what a view sends while it draws its rebuilt screen. At most
  16 queries of one kind are remembered, so a program that asks without being answered cannot
  grow it.
- The page changes nothing. It forwards each of xterm.js's data events as one input, marked
  with its view, as ADR-020 says. The command bar and agents are not views: this rule does not
  touch them.

## Consequences
- Each member of a group gets its own answers, from its own view, and nothing typed is lost:
  a key that looks like an answer while none is awaited is repeated as typed.
- **One case remains wrong, and it is accepted.** The person presses a key byte for byte equal
  to the awaited answer, in the instant between a query reaching the core and xterm.js's
  answer: for example, Alt+F3 at a prompt that leaves the cursor at row 1, column 3.
  - That key reaches its own session but not the group.
  - The real answer that follows is repeated as typed.

  No rule that reads bytes can tell the two apart.
- The rule lives in one place in the core, next to the group's repetition (SSH-42), and is
  tested there with the spike's scenarios, the real BusyBox outputs among them.
- `spikes/terminal-answers/` is the evidence. Its README and `results/results.md` give each
  input's judgement under options 2, 3 and 4.

## Revisit if
- People report a modified F3 that a group did not repeat.
- A program's own answers still reach other members.
- xterm.js starts saying in its public API which data the person typed: that would replace
  this rule.
