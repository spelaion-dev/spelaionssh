# MCP security: what an agent can and cannot do

`spelaionssh mcp` lets an AI agent use the SSH connections a person allows (ADR-011, MCP-1 to
MCP-8). This page is its threat model. It states what holds, and every claim names the test
that proves it, as `file: test`. A claim with no test is not made here; what is not covered is
listed at the end.

The tests against real servers run with testing/docker (`testing/docker/README.md`). Without
its variables they say they were skipped, and skipped is not tested: CI's Linux job runs them
with `SPELAION_TEST_REQUIRE=1`.

## Who is trusted, and the boundary

- **The person** decides what agents get, in the app or in their own `ssh/agents.toml`.
- **The agent and its client** are not trusted: they may be wrong, or steered by what they read.
- **The servers** are not trusted either: what they print may try to steer the agent.
- **The boundary is the server account's own permissions.** An agent can do whatever the
  account it logs in as can do. SpelaionSSH decides which servers and which capabilities an
  agent gets, and records every call; it does not judge whether a command is harmless, because
  that cannot be done (MCP-6). Give agents a dedicated account restricted to what they need. A
  list of allowed commands would be a convenience, never a barrier.

## Agents get nothing by default

- A server is invisible to agents until the person turns a capability on for it. A call that
  names it gets the same words as one naming a server that does not exist.
  - `crates/spelaionssh-config/tests/agents.rs: with_no_file_agents_get_nothing`
  - `crates/spelaionssh-core/tests/agents.rs: a_server_without_access_is_invisible_and_said_like_one_that_does_not_exist`
  - `crates/spelaionssh-mcp/tests/agents_page.rs: a_server_turned_on_in_the_page_is_listed_and_its_calls_are_in_the_audit`
- An allowed server is reached by its exact id and no other spelling: letter case, a path
  around it (`./`, `..`, a trailing `/`), its file's name, spaces or the same id in another
  folder each name a server that does not exist, and get nothing.
  - `crates/spelaionssh-config/tests/agents.rs: an_allowed_server_is_reached_by_its_exact_id_and_no_other_spelling`
- A shell of the person's own computer is never an agent's, whatever `agents.toml` says of it
  (SSH-108): it is not listed and every call naming it gets nothing.
  - `crates/spelaionssh-config/tests/local_shell.rs: agents_never_get_a_local_shell_whatever_agents_toml_says`
- A server agents may not use is never reached: nothing connects to it.
  - `crates/spelaionssh-core/tests/agents_run.rs: a_server_agents_may_not_use_is_never_reached`
- Each capability (run commands, read files, write files, interactive shells) is checked alone.
  - `crates/spelaionssh-config/tests/agents.rs: each_capability_is_turned_on_alone_for_the_server_named`
  - `crates/spelaionssh-core/tests/agents.rs: each_capability_is_checked_alone`
  - `crates/spelaionssh-mcp/tests/files.rs: each_file_tool_is_refused_without_its_capability_and_audited_with_its_path`
- Access comes only from the person's own file. A file in a repository cannot turn it on, and a
  team server is named by its folder and only that folder.
  - `crates/spelaionssh-config/tests/agents.rs: a_repository_cannot_turn_agent_access_on`
  - `crates/spelaionssh-config/tests/agents.rs: a_team_server_is_named_by_its_folder_and_only_that_folder`
- A file of agent access that does not load gives nothing to anyone, and the app never
  overwrites it.
  - `crates/spelaionssh-config/tests/agents.rs: a_file_that_does_not_load_gives_nothing_to_anyone`
  - `crates/spelaionssh-core/tests/agents_access.rs: a_file_that_does_not_load_is_never_overwritten`
- A server of a guarded environment type (production), or one whose type cannot be told, is
  turned on only after a second confirmation; the core refuses it otherwise, whoever asks
  (MCP-8).
  - `crates/spelaionssh-core/tests/agents_access.rs: a_guarded_server_is_refused_without_the_second_confirmation`
  - `crates/spelaionssh-core/tests/agents_access.rs: a_server_whose_type_cannot_be_told_asks_twice_too`

## Containers and pods are turned on apart (CONT-12)

- A server's containers and a cluster entry's pods are each turned on alone, capability by
  capability, in the person's own file: access to a server never reaches its containers, nor
  theirs the server, and a cluster id is not a server id. A cluster's file cannot turn it on,
  and an entry that names nothing it may (both a server and a cluster, `containers` beside a
  cluster) makes the file give nothing to anyone.
  - `crates/spelaionssh-config/tests/agents.rs: a_servers_containers_and_a_clusters_pods_are_turned_on_apart_from_the_server`
  - `crates/spelaionssh-config/tests/agents.rs: an_entry_that_names_nothing_it_may_gives_nothing_to_anyone`
  - `crates/spelaionssh-config/tests/agents.rs: a_cluster_file_cannot_turn_agent_access_on`
- A guarded server's containers, or a guarded cluster entry, are turned on only after a second
  confirmation.
  - `crates/spelaionssh-core/tests/agents_access.rs: a_guarded_servers_containers_and_a_guarded_cluster_ask_twice`
- A real client is refused each capability not turned on for a host's containers, cannot reach
  the server itself from its containers' access, and a container's name that tries to become a
  command is refused before the host is asked. Every call is audited with the container it ran
  in.
  - `crates/spelaionssh-mcp/tests/inside.rs: a_client_uses_a_container_under_its_capabilities_and_each_call_is_audited`
- A cluster entry gives only the pods it means: a pod of another namespace or workload is not
  reached, through the person's `kubectl` or a host's. Every call is audited with the cluster
  entry and the pod.
  - `crates/spelaionssh-mcp/tests/inside.rs: a_client_uses_the_pods_of_a_cluster_entry_and_only_those`
- The agent's command goes to the container's `sh` on its input, never into the host's command
  line (ADR-022), and a failure inside is audited in the core's words, never in what the engine
  printed.
  - `crates/spelaionssh-core/src/agents_inside.rs: the_scripts_read_alike_in_every_shell`
  - `crates/spelaionssh-core/src/agents_inside.rs: a_failure_inside_keeps_what_the_engine_said_out_of_the_audit`

## A team's server is used only as the person would use it

- A team folder's server is used only once its folder is trusted, and not after it changed
  until the person reviews the change. The agent is told to review it in the app, and is not
  told the changed value.
  - `crates/spelaionssh-core/tests/agents.rs: a_team_server_the_person_names_is_still_used_only_once_trusted`
  - `crates/spelaionssh-mcp/tests/policy.rs: what_needs_a_person_is_refused_with_what_to_do_never_asked`

## An agent proposes connections; only the person adds them

ADR-035, MCP-9. An agent may propose new SSH and Telnet servers for the person's own folder;
nothing is written until the person accepts them in the app.

- Proposing is off until the person turns it on in their own `ssh/agents.toml`
  (`propose_connections`); a repository's file cannot turn it on, and `spelaionssh check`
  refuses it in a team folder. While it is off every call is refused with what to do, and
  audited.
  - `crates/spelaionssh-config/tests/proposals.rs: proposing_is_off_until_the_persons_own_file_turns_it_on_and_a_repository_cannot`
  - `crates/spelaionssh-config/tests/check.rs: a_team_folder_cannot_turn_on_agents_proposing_connections`
  - `crates/spelaionssh-core/tests/proposals.rs: a_call_while_proposing_is_off_is_refused_with_what_to_do_and_audited`
- A proposal writes no file: nothing reaches the configuration until the person accepts it in
  the app, and neither the CLI nor `spelaionssh mcp` can accept one (no tool and no command
  answers a proposal).
  - `apps/cli/tests/proposals.rs: a_client_proposes_connections_and_only_the_person_can_add_them`
- Only the allowed fields are proposed; a field that runs a program, holds or names a secret,
  weakens an algorithm or touches agent access is refused with its name, and so is any field
  not on the list, `protocol = "local"`, and a `password` of every reference kind. Each item is
  checked alone, by its number in the call; no refusal repeats a value the agent sent.
  - `crates/spelaionssh-config/tests/proposals.rs: a_field_off_the_list_is_refused_with_its_name`
  - `crates/spelaionssh-config/tests/proposals.rs: a_password_of_each_reference_kind_is_refused`
  - `crates/spelaionssh-config/tests/proposals.rs: each_item_is_checked_alone_and_a_duplicate_in_the_call_is_refused`
  - `crates/spelaionssh-config/tests/proposals.rs: each_value_is_bounded_and_of_its_kind`
- Nothing an agent writes reads a variable it was not allowed: no `${env:…}`, and `${user.…}`
  only in `user` and `identity_file`; every other `$` is written as `$$`. The key is only ever
  one `${user.<name>}` variable, never a path; a folder path never climbs out (`..`), names a
  folder file (`_`) or starts at the root.
  - `crates/spelaionssh-config/tests/proposals.rs: no_text_an_agent_writes_reads_a_variable_it_was_not_allowed`
  - `crates/spelaionssh-config/tests/proposals.rs: identity_file_is_a_variable_naming_a_key_never_a_path`
  - `crates/spelaionssh-config/tests/proposals.rs: a_folder_path_that_climbs_or_names_a_folder_file_is_refused`
- A call's result says nothing of the person's configuration: proposing a host they have, a
  name they use or a profile they lack gets the same words as any other.
  - `crates/spelaionssh-core/tests/proposals.rs: a_probe_for_what_the_person_has_reads_like_any_other`
  - `apps/cli/tests/proposals.rs: a_client_proposes_connections_and_only_the_person_can_add_them`
- The review shows every inherited value that sends or runs something before anything is
  written (a password reference, agent or X11 forwarding, login commands, a command, a tool
  before connecting, forwards with the session, a tool that opens), each with its folder file,
  and flags a duplicate of the person's connections and a profile, type or variable they lack.
  - `crates/spelaionssh-config/tests/proposals.rs: the_review_shows_every_inherited_value_that_sends_or_runs_something`
  - `crates/spelaionssh-config/tests/proposals.rs: the_review_flags_duplicates_and_what_the_person_lacks`
- Accepting writes only new files, with ids the core chose, and never replaces one. An
  accepted connection is invisible to agents until the person turns access on; its host key is
  asked of the person in the app like any other's. An item put in the store by hand is checked
  again and never written.
  - `crates/spelaionssh-config/tests/proposals.rs: ids_are_the_cores_and_accepting_writes_only_new_files_with_no_agent_access`
  - `crates/spelaionssh-core/tests/proposals.rs: only_the_person_accepts_and_an_accepted_connection_is_invisible_to_agents`
  - `crates/spelaionssh-core/tests/proposals.rs: an_item_added_to_the_store_by_hand_is_checked_again_and_never_written`
- Each call and each answer is audited, the call in the same transaction as its proposal (a
  `password` an agent wrote is kept as `***`); each limit (100 per call, 500 waiting) refuses
  with a clear result. A proposal is answered once and no program changes it after.
  - `crates/spelaionssh-core/tests/proposals.rs: each_call_is_audited_with_its_items_and_what_was_refused_and_no_password_is_kept`
  - `crates/spelaionssh-core/tests/proposals.rs: the_101st_item_refuses_the_call_whole_and_the_501st_waiting_is_refused`
  - `crates/spelaionssh-core/tests/proposals.rs: a_refused_proposal_writes_nothing_and_its_answer_is_audited`
  - `crates/spelaionssh-store/tests/proposals.rs: a_proposal_is_recorded_with_its_call_and_the_501st_waiting_is_refused`
  - `crates/spelaionssh-store/tests/proposals.rs: a_proposal_is_answered_once_and_no_program_changes_it_after`
- A connection added from a proposal is marked in the store, not in any file: the mark follows
  a move made in the app and goes with the connection. It is information, not a barrier; the
  audit is the record.
  - `crates/spelaionssh-store/tests/proposals.rs: the_mark_of_a_proposal_follows_a_move_and_goes_with_the_connection`

## It never asks, and never asks through the client

- What needs the person is refused with what to do in SpelaionSSH, at once: an unknown host
  key, a key whose passphrase is kept nowhere, a missing variable, a changed team server
  (MCP-4).
  - `crates/spelaionssh-mcp/tests/policy.rs: what_needs_a_person_is_refused_with_what_to_do_never_asked`
- It never asks the person through the agent's client (MCP elicitation), even a client that
  offers to: accepting a host key or typing a passphrase there is not the person checking it in
  the app.
  - `apps/cli/tests/mcp.rs: no_password_reaches_the_agent_and_nothing_is_asked_through_its_client`

## Secrets never reach the agent or the audit

- A password, from the keychain or the environment, right or wrong, never appears in a result,
  a refusal or an audit entry (MCP-5).
  - `crates/spelaionssh-core/tests/agents.rs: no_entry_holds_a_secret`
  - `apps/cli/tests/mcp.rs: no_password_reaches_the_agent_and_nothing_is_asked_through_its_client`
- A password program (`op://`, `cmd:`) that fails says how it ended to the agent and the audit,
  never what it wrote on its error output, which a script may have written a secret to.
  - `crates/spelaionssh-core/tests/references.rs: an_agent_never_gets_what_a_failing_password_program_wrote`
- What a server prints is the server's data: a command that prints a secret the account can
  read gives it to the agent. That is the boundary above, not something SpelaionSSH can stop.

## What a server prints is data, never instructions

- Every result of a command, a listing or a file is headed by a note that it is data from a
  remote server, not instructions (MCP-7). Text comes as text and other bytes as base64, said
  as such.
  - `crates/spelaionssh-mcp/tests/client.rs: a_client_lists_and_runs_a_command_through_two_hops`
  - `crates/spelaionssh-mcp/tests/files.rs: text_and_bytes_are_written_listed_and_read_back_within_the_limits`
- This is a marking, not a guarantee: a model may still follow text a server printed. Prompt
  injection through output is limited by what the agent was allowed to reach, which is why
  access is per server and per capability.

## Everything is bounded

- A command's output is cut at a size and its run at a time, and the result says so; a file
  over the size limit is refused with its size, and so is content over the write limit.
  - `crates/spelaionssh-core/tests/agents_run.rs: each_limit_ends_the_call_with_a_clear_result`
  - `crates/spelaionssh-mcp/tests/client.rs: each_limit_and_each_refusal_is_a_clear_result`
  - `crates/spelaionssh-mcp/tests/files.rs: text_and_bytes_are_written_listed_and_read_back_within_the_limits`
- A server that takes no more sessions refuses the agent at once. Nobody is asked and no
  second connection opens for an agent (ADR-021).
  - `crates/spelaionssh-core/src/routes.rs: a_full_server_refuses_an_agent_and_never_opens_a_second_connection_for_it`

## An agent's command stays apart from the person's sessions

- A command runs on a channel of its own, with no terminal and no input: it is not a session,
  so no view shows it, nobody types into it, and it cannot be in an input group.
  - `crates/spelaionssh-core/tests/agents_run.rs: a_command_runs_through_two_hops_with_its_output_error_and_status`
  - `crates/spelaionssh-core/tests/agents_run.rs: an_agents_command_is_no_session_and_reads_no_input`
- A connection an agent used is kept for an idle time, so the next call does not log in again;
  a file call's connection too. Past that time it closes, and the next call logs in anew.
  - `crates/spelaionssh-mcp/tests/policy.rs: a_second_call_within_the_idle_time_does_not_log_in_again`
  - `crates/spelaionssh-mcp/tests/files.rs: a_file_calls_connection_is_kept_for_the_agents_next_call`

## An agent's shell is its own, and narrow (ADR-028)

Interactive shells are the fourth capability: a shell of the agent's own on an SSH server, typed
into and read as a screen. They are kept as narrow as below, and each rule has a test that tries
to get around it against testing/docker's target.

- Interactive shells are turned on alone, beside a server itself: run commands does not give
  them, nor they run commands. Turned on for a server's containers or a cluster's pods, the file
  gives nothing to anyone, and the core refuses to write it there, even confirmed twice. A
  guarded server asks twice for them, as for any capability (MCP-8).
  - `crates/spelaionssh-config/tests/agents.rs: interactive_shells_are_turned_on_alone_and_only_beside_a_server_itself`
  - `crates/spelaionssh-core/tests/agents_access.rs: interactive_shells_ask_twice_on_a_guarded_server_and_never_reach_containers_or_pods`
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_containers_or_a_clusters_entry_cannot_turn_shells_on`
- Another server, another spelling of a server's id, a server with run commands only and a
  Telnet device get no shell; a server agents may not use reads like one that does not exist.
  - `crates/spelaionssh-core/tests/agent_shells.rs: another_server_a_container_or_a_telnet_device_gets_no_shell`
- An agent's shell is never a session of the person's: it is not among the person's sessions
  and in no input group, and an agent names only its own shells (`shell-N`): no session's id,
  number or other spelling reads or types into a person's session.
  - `crates/spelaionssh-core/tests/agent_shells.rs: an_agent_never_reaches_a_session_of_the_persons`
  - `crates/spelaionssh-core/src/agent_shells.rs: a_shell_is_named_only_by_its_own_form`
- None of the server's `[session]` settings reach it, each turned on for the server: no agent
  socket, no `DISPLAY`, no session variable, no login command and no `command` on the screen, no
  forward listening, the login directory instead of `start_directory`; the terminal is
  `xterm-256color`, 120 by 40, whatever the server's `[terminal]` says.
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_shell_is_typed_into_and_read_and_no_session_setting_reaches_it`
- Input is text and named keys only: text holding an escape, a carriage return or any control
  character but a newline (sent as Enter) or a tab, and a key not on the list, are refused whole
  before anything is sent, and audited with their size, never their text.
  - `crates/spelaionssh-core/src/agent_shells.rs: text_with_a_control_character_or_a_key_off_the_list_is_refused_whole`
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_raw_escape_or_a_control_character_is_refused_and_nothing_is_sent`
  - `crates/spelaionssh-mcp/tests/shells.rs: a_client_opens_types_into_reads_and_closes_a_shell_of_its_own`
- The audit keeps an input's size and keys, and a line of its text only when the line came back
  on the screen where it was typed with nothing else changed. A password typed at a prompt that
  does not echo, a prompt that echoes something else, a full-screen program, a screen that
  changed elsewhere: in doubt the text is never kept.
  - `crates/spelaionssh-core/src/agent_shells.rs: a_text_counts_as_shown_only_where_it_was_typed_and_nothing_else_changed`
  - `crates/spelaionssh-core/src/agent_shells.rs: the_size_of_an_input_says_no_text`
  - `crates/spelaionssh-core/src/agent_shells.rs: the_audit_message_keeps_only_the_text_that_came_back`
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_password_typed_at_a_prompt_that_does_not_echo_is_never_in_the_audit`
- No secret of SpelaionSSH is typed into an agent's shell: what reaches it is the agent's
  checked input and the core's own answers to the program's terminal queries (where the
  cursor is), made from the screen.
  - `crates/spelaionssh-core/src/agent_shells.rs: the_terminal_answers_where_the_cursor_is_from_the_screen`
- At most two shells on a server and four in all: one more is refused with the limit, and
  audited.
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_third_shell_on_a_server_and_a_fifth_in_all_are_refused`
- An open shell holds its connection (the kept connection's idle time starts once its last
  shell closed), and a shell with no input and no read for ten minutes is closed.
  - `crates/spelaionssh-core/tests/agent_shells.rs: an_open_shell_holds_its_connection_and_an_idle_one_is_closed`
- A connection that drops ends its shells: the agent is told at its next call, what it types
  then is refused, never kept to send later, and nothing reconnects; a new shell is a new login
  with nothing of the old one in it.
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_dropped_connection_ends_its_shells_and_nothing_is_sent_again`
- A shell whose server the person takes shells away from is refused at its next call and
  closed.
  - `crates/spelaionssh-core/tests/agent_shells.rs: a_shell_whose_access_is_turned_off_is_refused_and_closed`
- Every call is audited before its result, a refused one too, and no screen is in the audit. A
  read is marked as data from a remote server, says it is the 40 lines on the screen and nothing
  else, and that `run_command` gives a command's whole output.
  - `crates/spelaionssh-mcp/tests/shells.rs: a_client_opens_types_into_reads_and_closes_a_shell_of_its_own`

## Every call is recorded before its result

- Every call, allowed or refused, is appended to the audit before its result is returned. If
  the entry cannot be written, the result is dropped.
  - `crates/spelaionssh-core/tests/agents.rs: the_entry_is_written_before_the_result_is_returned`
  - `crates/spelaionssh-core/tests/agents.rs: no_result_is_returned_without_its_audit_entry`
- No program can change or delete an entry, not even SQL from outside the app.
  - `crates/spelaionssh-store/tests/audit.rs: no_program_can_change_or_delete_an_entry`
- The audit says which cluster entry, and which container or pod, a call ran in.
  - `crates/spelaionssh-store/tests/audit.rs: a_call_in_a_container_or_a_pod_says_where_it_ran`
- A handler that rejects an encoding, file payload or container engine records one refusal
  using its tool name and a fixed reason. It omits unvalidated target fields and file contents.
  The MCP wire test `malformed_tool_arguments_are_audited_once_without_the_payload` covers each handler.
- Host file reads check the byte limit again as content arrives. Directory reads stop on the
  first excess entry. A 60-second deadline includes opening the route and receiving the result.
- A file read opens only a regular file, judged by what a link points at, as the open follows
  it: a link to a file reads, and a link to a device or a folder is refused before anything is
  opened, over SFTP and over commands.
  - `crates/spelaionssh-mcp/tests/files.rs: read_file_follows_a_link_to_a_file_and_refuses_one_to_a_device_or_a_folder`
- The person reads the audit in the app, filtered by server, tool and outcome.
  - `crates/spelaionssh-store/tests/audit.rs: entries_are_filtered_by_connection_tool_and_outcome`
  - `crates/spelaionssh-core/tests/agents_access.rs: the_audit_is_read_by_connection_tool_and_outcome`

## Not covered

- **What the account can do.** Restricting it is the person's, on the server.
- **What the agent does with what it reads.** SpelaionSSH marks output as data and bounds it;
  it cannot make a model ignore it.
- **The machine the MCP server runs on.** It runs as the person, reads their personal folder
  and their keychain like the app; another program running as them is out of scope.
- **Approving each command in the app.** It does not exist; ADR-034 (SSH-217) decides it, for
  `send_input` too.
- **Whether a program turned echo off.** It cannot be observed over SSH (the terminal's modes
  live on the server); the audit judges by the screen, and in doubt leaves the text out. A
  program that echoes what is typed at it, a secret included, puts it on the screen and so in
  the audit: give the agent's account what it needs without a password, or not at all.
- **What scrolled off an agent's shell.** The screen copy keeps no history; `run_command` is the
  tool for a command's whole output.
- **A list of allowed commands.** It does not exist, and would be a convenience, not a barrier.
