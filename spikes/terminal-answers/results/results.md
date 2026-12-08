# Terminal answers: results

- Date: 2026-12-03
- System: Windows 11 Pro; Rust stable; vt100 0.16.2; BusyBox 1.37 in testing/docker's dockerhost for the real outputs
- Command: `cargo run` in `spikes/terminal-answers`. The judgement does not depend on the system: the same bytes give the same table everywhere.

27 inputs. Wrong decisions: pattern 6; expected 4; expected+position 2;

### BusyBox ash: a prompt asks where the cursor is

Source: real output (`docker exec -t … sh -i`).

| Input | Bytes | Really | pattern | expected | expected+position |
|---|---|---|---|---|---|
| cursor position | `\e[1;5R` | answer | answer | answer | answer |
| ls Enter | `ls\r` | typed | typed | typed | typed |
| cursor position | `\e[3;5R` | answer | answer | answer | answer |
| Shift+F3 | `\e[1;2R` | typed | **answer (wrong)** | typed | typed |
| Ctrl+F3 | `\e[1;5R` | typed | **answer (wrong)** | typed | typed |

Queries the core's parser handed over: [Cursor, Cursor].

### BusyBox vi: asks the screen's size through the cursor

Source: real output (`docker exec -t … vi`).

| Input | Bytes | Really | pattern | expected | expected+position |
|---|---|---|---|---|---|
| cursor position | `\e[24;80R` | answer | answer | answer | answer |
| i | `i` | typed | typed | typed | typed |
| hello | `hello` | typed | typed | typed | typed |
| Escape | `\e` | typed | typed | typed | typed |
| Up | `\e[A` | typed | typed | typed | typed |
| Shift+F3 | `\e[1;2R` | typed | **answer (wrong)** | typed | typed |

Queries the core's parser handed over: [Cursor].

### A full-screen program's start: attributes, a color, a mode, focus reports

Source: written by hand, with the queries vim asks (t_RV, t_RB, t_RC) and xterm.js's answers.

| Input | Bytes | Really | pattern | expected | expected+position |
|---|---|---|---|---|---|
| secondary attributes | `\e[>0;276;0c` | answer | answer | answer | answer |
| background color | `\e]11;rgb:1e1e/1e1e/1e1e\e\` | answer | answer | answer | answer |
| mode 12 | `\e[?12;2$y` | answer | answer | answer | answer |
| primary attributes | `\e[?1;2c` | answer | answer | answer | answer |
| text area size | `\e[8;24;80t` | answer | answer | answer | answer |
| focus out | `\e[O` | answer | answer | answer | answer |
| focus in | `\e[I` | answer | answer | answer | answer |
| i | `i` | typed | typed | typed | typed |
| Up (application keys) | `\eOA` | typed | typed | typed | typed |
| Shift+F3 | `\e[1;2R` | typed | **answer (wrong)** | typed | typed |

Queries the core's parser handed over: [SecondaryAttributes, Color, Mode, PrimaryAttributes, TextAreaSize].

### A key that looks like an answer, pressed while a query waits

Source: written by hand: the prompt `> ` leaves the cursor at row 1, column 3.

| Input | Bytes | Really | pattern | expected | expected+position |
|---|---|---|---|---|---|
| Alt+F3 | `\e[1;3R` | typed | **answer (wrong)** | **answer (wrong)** | **answer (wrong)** |
| cursor position | `\e[1;3R` | answer | answer | **typed (wrong)** | **typed (wrong)** |
| Shift+F3 | `\e[1;2R` | typed | **answer (wrong)** | **answer (wrong)** | typed |
| cursor position | `\e[2;3R` | answer | answer | **typed (wrong)** | answer |

Queries the core's parser handed over: [Cursor, Cursor].

### Pasted text that holds an answer's bytes

Source: written by hand: a paste is one data event, bracketed.

| Input | Bytes | Really | pattern | expected | expected+position |
|---|---|---|---|---|---|
| cursor position | `\e[1;3R` | answer | answer | answer | answer |
| a paste | `\e[200~printf '\e[1;3R'\e[201~` | typed | typed | typed | typed |

Queries the core's parser handed over: [Cursor].


