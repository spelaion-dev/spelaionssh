# Spike: a terminal's answers and input groups

SSH-145, the evidence for [ADR-024](../../docs/adr/0024-terminal-answers-and-input-groups.md).
**Throwaway code**: it is its own Cargo workspace, outside the repository's, and nothing in the
product depends on it.

## The question

ADR-009 repeats what a view sends to every session of its input group. But xterm.js also sends
its answers to the program's queries through the same input, and so do focus reports:

- cursor position reports, which BusyBox's `ash` asks for at every prompt;
- device attributes, modes and colors.

Repeated to the group, one member's answer reaches the other programs as if it were typed.
Can the core tell an answer from a key, with nothing new from the page?

## What it does

Every session's output already goes through a `vt100` parser in the core (ADR-020). The spike
gives that parser callbacks (`vt100::Callbacks`, 0.16) that note:

- each query the program asks: `CSI 6 n`, `CSI ? 6 n`, `CSI 5 n`, `CSI c`, `CSI > c`, DECRQM,
  `OSC 4/10/11/12 ; ?`, `CSI 18 t` and `CSI 14 t`;
- for a cursor position query, where the copy had the cursor;
- whether focus reports (mode 1004) are on.

Each input a view sends is then judged by three rules:

- `pattern`: it has the form of an answer.
- `expected`: it has the form of an answer that the program asked for and has not had yet.
- `expected+position`: the same, and a cursor position report must also name where the copy
  had the cursor.

The inputs come from scenarios whose truth is known. The answers have the forms xterm.js
6.0.0 writes (`InputHandler.ts`, `CoreBrowserTerminal.ts`), and the keys are the bytes its
`Keyboard.ts` sends: Shift+F3 is `CSI 1 ; 2 R`, the same bytes as a cursor position report
of row 1, column 2.

Two outputs are real, captured from BusyBox 1.37 in testing/docker's `dockerhost` with
`docker exec -t`, and kept in `fixtures/`:

- `ash`'s prompt: `/ # ` and `CSI 6 n`;
- `vi`'s start: `CSI 999;999 H` and `CSI 6 n`, to learn the screen's size.

The others are written by hand, and each scenario says so.

## Running it

```
cargo run
```

It prints the table that is in [`results/results.md`](results/results.md). It needs no server,
and it gives the same result on every system.

## What it found

- **`vt100` hands every one of those queries to the callbacks**, and it tracks mode 1004
  through the same callback. So the core can know what a session's program is waiting for,
  with the parser ADR-020 already gives it.
- **Matching the form alone is wrong for real keys.** A modified F3 (`CSI 1 ; m R`) is taken
  for an answer and kept from the group: Shift+F3 and Ctrl+F3 were both wrong, in the real
  `ash` and `vi` scenarios and in the one written by hand. That made 6 wrong decisions out
  of 27 inputs.
- **Matching only the answers the program is waiting for** judged every input right in the
  real `ash` and `vi` outputs, and in the full-screen start. It handled:
  - attributes, a color, a mode, the text area's size, and focus reports while they are on;
  - Escape, the arrows in both key modes, and a paste that holds an answer's bytes.
- **What remains is a key that is byte for byte the answer being waited for.** For example,
  Alt+F3 pressed at a prompt that leaves the cursor at row 1, column 3, in the instant
  between the program's query and xterm.js's answer.
  - `expected` takes that key for the answer: the key is not repeated to the group, and the
    real answer that follows is.
  - `expected+position` makes the same mistake only when the key also names the copy's
    cursor.

  No rule that reads only bytes can tell those apart.
