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
- Each capability (run commands, read files, write files) is checked alone.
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
- **A persistent shell for agents, and approving each command in the app.** Neither exists;
  SSH-66 decides whether they will.
- **A list of allowed commands.** It does not exist, and would be a convenience, not a barrier.
