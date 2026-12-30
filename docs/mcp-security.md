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
- A program of the person's that runs before a server connects never runs for an agent. Every call
  to a server whose network profile has one (`[before]`, ADR-046), to its containers or to the pods
  reached through it is refused and connects to nothing, also while the person's own session has
  the route up, and the refusal does not say which program it is.
  - `crates/spelaionssh-core/tests/profile_before_connect.rs: an_agent_never_makes_it_run_nor_reads_what_it_is`
  - `crates/spelaionssh-core/tests/profile_before_connect.rs: an_agent_is_not_told_the_program_a_server_was_refused_for`
  - `crates/spelaionssh-core/src/before_connect/profile.rs: only_what_the_person_started_makes_it_run`
  - A server's own tool (`before_connect`, ADR-018):
    - `crates/spelaionssh-core/tests/before_connect.rs: an_agents_call_to_such_a_server_is_refused_and_audited`
- Each capability (run commands, read files, write files, interactive shells) is checked alone.
  - `crates/spelaionssh-config/tests/agents.rs: each_capability_is_turned_on_alone_for_the_server_named`
  - `crates/spelaionssh-core/tests/agents.rs: each_capability_is_checked_alone`
  - `crates/spelaionssh-mcp/tests/files.rs: each_file_tool_is_refused_without_its_capability_and_audited_with_its_path`
- Access comes only from the person's own file. A file in a repository cannot turn it on, and a
  team server is named by its folder and only that folder.
  - `crates/spelaionssh-config/tests/agents.rs: a_repository_cannot_turn_agent_access_on`
  - `crates/spelaionssh-config/tests/agents.rs: a_team_server_is_named_by_its_folder_and_only_that_folder`
- When a folder of the tree is renamed or moved in the app, access follows each server that is
  still the same one: a server whose settings the new place changes, or that goes to or from a
  team folder, loses it. A copy never has it, a deleted folder leaves none behind for a server
  put there later, and an access file that does not load stops the change.
  - `crates/spelaionssh-config/tests/folders.rs: agent_access_follows_each_server_and_no_other_gets_it`
  - `crates/spelaionssh-config/tests/folders.rs: agents_lose_a_server_its_new_folder_makes_another`
  - `crates/spelaionssh-config/tests/folders.rs: a_folder_moves_to_a_team_folder_and_back_without_its_agents`
  - `crates/spelaionssh-config/tests/folders.rs: a_copy_never_has_agent_access`
  - `crates/spelaionssh-config/tests/folders.rs: a_deleted_folder_leaves_no_access_for_a_server_put_there_later`
  - `crates/spelaionssh-config/tests/folders.rs: an_agents_file_that_does_not_load_stops_the_change`
- One server moved or deleted in the app follows the same rules: another server put at the path it
  left is one agents may not use, nor its containers, and one that arrives gets nothing the file
  said of that path before.
  - `crates/spelaionssh-config/tests/folders.rs: a_server_put_where_another_was_has_no_agent_access`
  - `crates/spelaionssh-config/tests/folders.rs: agents_lose_a_server_its_new_place_makes_another`
  - `crates/spelaionssh-config/tests/folders.rs: a_server_goes_to_a_team_folder_and_back_without_its_agents`
  - `crates/spelaionssh-config/tests/folders.rs: servers_that_trade_places_do_not_trade_their_agents`
  - `crates/spelaionssh-config/tests/folders.rs: an_agents_file_that_does_not_load_stops_a_servers_change`
- Such a change that fails halfway is undone, access with it, and leaves none at the path the server
  was going to. Several at once, or access turned off meanwhile, never bring back an entry.
  - `crates/spelaionssh-config/tests/folders.rs: a_servers_change_that_fails_halfway_is_undone`
  - `crates/spelaionssh-config/tests/folders.rs: a_move_whose_cluster_cannot_follow_is_undone`
  - `crates/spelaionssh-config/tests/folders.rs: a_pull_while_a_server_moves_is_still_reviewed`
  - `crates/spelaionssh-config/tests/folders.rs: servers_that_move_at_once_leave_no_access_behind`
- The password saved for a server that is moved or deleted is not left for another put at its path;
  when the keychain does not remove it, the person is told the path, never the value.
  - `crates/spelaionssh-core/tests/folders.rs: a_servers_password_goes_with_it_and_none_is_left_for_another`
  - `crates/spelaionssh-core/tests/folders.rs: a_password_the_keychain_keeps_is_said_with_its_place_and_never_its_value`
- An older version's name for that password is cleared too, and none is taken for another folder's (ADR-042).
  - `crates/spelaionssh-core/tests/keychain_names.rs: a_new_server_is_not_offered_a_password_left_under_an_old_name`
  - `crates/spelaionssh-core/tests/keychain_names.rs: a_moved_server_takes_its_old_entry_and_never_the_one_left_where_it_goes`
  - `crates/spelaionssh-core/tests/keychain_names.rs: neither_reads_the_others_password_under_the_new_names`
- **A server or a cluster that is new at a path starts without the access, its containers' access
  and the saved password an earlier one left there** (ADR-040), whichever way it is created, and
  the person is told what was removed. Everything that creates one goes through one function of the
  configuration, which removes and writes under the same lock; saving an edit refuses a path with
  no file.
  - Saved from the form, or a duplicate:
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_saved_as_new_finds_no_access_and_no_password`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: a_server_saved_as_new_starts_with_nothing`
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: saving_an_edit_never_makes_a_new_server_nor_loses_access`
  - A cluster entry:
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_cluster_saved_as_new_finds_no_access`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: a_cluster_saved_as_new_starts_with_nothing`
  - An import from another program, in the app and from the command line:
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: an_imported_server_finds_no_access_and_no_password`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: an_import_from_another_program_starts_with_nothing`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: the_command_lines_import_starts_with_nothing_too`
    - `apps/cli/src/main.rs: what_is_written_kept_and_left_by_an_earlier_server_is_said`
  - An agent's proposal the person accepts:
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: an_agents_proposal_accepted_starts_with_nothing`
  - An encrypted import, which keeps only the password it brings:
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_brought_whole_finds_no_access_and_no_password`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: an_encrypted_import_starts_with_the_password_it_brings_and_no_other`
  - A folder copied:
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: a_folder_deleted_or_copied_says_whose_password_the_keychain_did_not_remove`
  - A team folder just trusted, and an item new in its review:
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: every_server_and_cluster_of_a_folder_starts_with_nothing_when_it_is_trusted`
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_new_in_the_review_starts_with_nothing_once_accepted`
    - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_reviewed_alone_starts_with_nothing_too`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: a_folder_just_trusted_starts_with_nothing`
    - `crates/spelaionssh-core/tests/left_at_a_path.rs: a_server_new_in_the_review_starts_with_nothing_and_one_that_is_back_keeps_all`
- While the file of agent access does not load, nothing new is written or accepted. A keychain that
  does not answer stops nothing: the server is there without access, and the person is told an old
  password may remain.
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: nothing_is_created_while_the_access_file_does_not_load`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: nothing_new_is_accepted_while_the_access_file_does_not_load`
  - `crates/spelaionssh-core/tests/left_at_a_path.rs: nothing_is_created_nor_its_password_lost_while_the_access_file_does_not_load`
  - `crates/spelaionssh-core/tests/left_at_a_path.rs: with_a_keychain_that_does_not_answer_the_server_is_there_and_it_is_said`
- A server that exists loses nothing by this, nor one that could not be written; one of a team
  folder that comes back as it was trusted keeps its access; and a folder that is closed, out of
  reach or on another branch is never taken for one with no servers.
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: creating_where_something_is_loses_nothing`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_that_could_not_be_written_leaves_what_was_there`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_that_comes_back_as_it_was_keeps_everything`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: trusting_again_a_folder_keeps_what_its_servers_had`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_folder_closed_or_out_of_reach_is_never_one_with_no_servers`
- Access given where there is no server is listed in the app and removed only when the person says
  so. It is looked for again then, under the lock: a server put there meanwhile loses nothing.
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: the_list_has_the_paths_with_access_and_no_server`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: removing_takes_the_entries_and_the_password_of_that_path_only`
  - `crates/spelaionssh-config/tests/left_at_a_path.rs: a_server_put_there_since_the_list_was_shown_loses_nothing`
  - `crates/spelaionssh-core/tests/left_at_a_path.rs: the_person_removes_what_is_left_and_the_password_with_it`
- A file of agent access that does not load gives nothing to anyone, and the app never
  overwrites it.
  - `crates/spelaionssh-config/tests/agents.rs: a_file_that_does_not_load_gives_nothing_to_anyone`
  - `crates/spelaionssh-core/tests/agents_access.rs: a_file_that_does_not_load_is_never_overwritten`
- A server of a guarded environment type (production), or one whose type cannot be told, is
  turned on only after a second confirmation; the core refuses it otherwise, whoever asks
  (MCP-8).
  - `crates/spelaionssh-core/tests/agents_access.rs: a_guarded_server_is_refused_without_the_second_confirmation`
  - `crates/spelaionssh-core/tests/agents_access.rs: a_server_whose_type_cannot_be_told_asks_twice_too`
  - `crates/spelaionssh-core/tests/agents_access.rs: a_capability_turned_off_since_is_asked_again_on_a_guarded_server`
- The app changes one box at a time: the core applies that change to what the file says then, so
  a page that shows an old row cannot write it back, and a second confirmation confirms the box
  it asked about alone.
  - `crates/spelaionssh-core/tests/agents_access.rs: two_changes_one_straight_after_the_other_are_both_kept`
  - `crates/spelaionssh-core/tests/agents_access.rs: changes_made_at_once_are_all_kept`
  - `crates/spelaionssh-core/tests/agents_access.rs: a_confirmation_makes_the_change_asked_about_and_no_other`
  - `crates/spelaionssh-core/tests/agents_access.rs: what_changes_between_the_question_and_its_answer_does_not_ride_on_it`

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
  and the program that the person's network profile would run. It flags a duplicate of the
  person's connections and a profile, type or variable they lack.
  - `crates/spelaionssh-config/tests/proposals.rs: the_review_shows_every_inherited_value_that_sends_or_runs_something`
  - `crates/spelaionssh-config/tests/profile_before_connect.rs: a_proposal_through_such_a_profile_says_what_would_run`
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
  with a clear result. A proposal is answered once, and no program changes, deletes
  or replaces it or one of its items after, short of dropping the store's own rules.
  - `crates/spelaionssh-core/tests/proposals.rs: each_call_is_audited_with_its_items_and_what_was_refused_and_no_password_is_kept`
  - `crates/spelaionssh-core/tests/proposals.rs: the_101st_item_refuses_the_call_whole_and_the_501st_waiting_is_refused`
  - `crates/spelaionssh-core/tests/proposals.rs: a_refused_proposal_writes_nothing_and_its_answer_is_audited`
  - `crates/spelaionssh-store/tests/proposals.rs: a_proposal_is_recorded_with_its_call_and_the_501st_waiting_is_refused`
  - `crates/spelaionssh-store/tests/proposals.rs: a_proposal_is_answered_once_and_no_program_changes_it_after`
  - `crates/spelaionssh-store/tests/proposals.rs: no_program_replaces_a_proposal_or_one_of_its_items`
- A connection added from a proposal is marked in the store, not in any file: the mark follows
  a move made in the app and goes with the connection. It is information, not a barrier; the
  audit is the record.
  - `crates/spelaionssh-store/tests/proposals.rs: the_mark_of_a_proposal_follows_a_move_and_goes_with_the_connection`

## It asks nothing but an approval in the app, and never through the client

- What needs the person is refused with what to do in SpelaionSSH, at once: an unknown host
  key, a key whose passphrase is kept nowhere, a missing variable, a changed team server
  (MCP-4). The one question there is, the approval of a call where the person asked for it, is
  asked in the app (below), and carries nothing else.
  - `crates/spelaionssh-mcp/tests/policy.rs: what_needs_a_person_is_refused_with_what_to_do_never_asked`
- It never asks the person through the agent's client (MCP elicitation), even a client that
  offers to: accepting a host key or typing a passphrase there is not the person checking it in
  the app.
  - `apps/cli/tests/mcp.rs: no_password_reaches_the_agent_and_nothing_is_asked_through_its_client`

## What holds for every agent (ADR-039)

At the top of the person's `ssh/agents.toml`: `read_only`, `approve_every_write`,
`approval_wait_seconds` and `approval_notice`. The first takes away what the boxes give; the
second asks about it; none of them gives anything.

- With `read_only`, nothing an agent asks runs a command, writes a file, opens a shell, types
  into one or reads its screen, on any server, container or pod, whatever the command is. One
  place of the core refuses it, before what the call names is looked at and without asking the
  person; a tool added later without it fails the second test. Reading files, listing and
  proposing stay as they were given.
  - `crates/spelaionssh-core/tests/approval_recheck.rs: with_every_agent_read_only_nothing_runs_and_nobody_is_asked`
  - `crates/spelaionssh-mcp/tests/approval.rs: with_every_agent_read_only_every_tool_that_does_not_read_is_refused`
- It applies from the next call. A shell already open is refused and closed then, and a call
  that waits for the person runs nothing even if they approve it afterwards. A command already
  running is not stopped.
  - `crates/spelaionssh-core/tests/approval_recheck.rs: read_only_leaves_reading_and_closes_an_open_shell_at_its_next_call`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_call_approved_after_every_agent_was_made_read_only_runs_nothing`
- With `approve_every_write`, each of those calls but opening a shell and reading its screen
  waits for the person, on every server and in every container and pod, once, and the question
  names the place. It adds to a server's own `approve_in_app`.
  - `crates/spelaionssh-core/tests/approval_recheck.rs: every_write_is_asked_once_wherever_it_is_and_names_the_place`
- Only the person sets them. No tool reaches them and nothing of a team folder is read for them.
  A file that does not load, a wait out of its range included, gives agents nothing and is not
  written over.
  - `crates/spelaionssh-config/tests/agents.rs: a_repository_cannot_say_what_holds_for_every_agent`
  - `crates/spelaionssh-config/tests/agents.rs: a_wait_out_of_its_range_makes_the_file_give_nothing_and_names_its_line`
  - `crates/spelaionssh-config/tests/agents.rs: setting_what_holds_for_every_agent_keeps_the_rest_as_written`
- Turning one off where a guarded server, its containers or a guarded cluster lets agents change
  something again, or unasked, asks twice, and the core refuses it otherwise (MCP-8).
  - `crates/spelaionssh-core/tests/agents_access.rs: turning_read_only_or_every_approval_off_asks_twice_where_a_guarded_place_is_loosened`
  - `apps/desktop/scripts/agents.test.mjs: turning read-only off, or the asking, names each place where agents could change something again`
- A card's third button refuses the call and makes every agent read-only. The refusal goes
  first: when the file cannot be written, the call stays refused and the person is told.
  - `crates/spelaionssh-core/tests/approval.rs: refusing_and_making_every_agent_read_only_refuses_even_when_the_file_is_not_written`
- The system notification that a call waits, raised when no window of the app is in front and
  `approval_notice` is on, says the client's name, the kind of call and the server's or the
  cluster entry's name: never the command, the path or the text, nor the container or the pod the
  agent named. The client's name is its own word: it is cut, kept on one line and cannot fill in
  another part of the sentence. The page cannot raise one, and no window comes to the front.
  - `apps/desktop/src-tauri/src/approvals.rs: the_notification_holds_nothing_of_the_call`
  - `apps/desktop/src-tauri/src/notifications.rs: a_client_cannot_make_its_notification_say_another_thing`

## Approval in the app, where the person turns it on (ADR-034, ADR-039)

On a server with `approve_in_app`, or everywhere with `approve_every_write`, every call that
runs a command, writes a file or types into a shell waits for
the person to approve it in a running SpelaionSSH. The app opens a local endpoint (a named pipe
on Windows that refuses remote clients, a Unix socket in the personal folder elsewhere, never a
network listener) and writes a new random key to `ssh/approval.key`, readable only by the
person; `spelaionssh mcp` connects to it for each call that needs approval. The endpoint's
answer is the whole barrier, so each rule below has a test that tries to get a call through
without it.

- `approve_in_app` is off by default and a server's alone: never for its containers or a cluster's pods,
  where the file gives nothing and the core refuses to write it. It is not a capability and
  gives agents nothing alone. Turning it off on a guarded server lets calls through unapproved,
  so it asks twice, as turning a capability on does (MCP-8).
  - `crates/spelaionssh-config/tests/agents.rs: approval_in_the_app_goes_beside_a_server_itself_and_gives_nothing_alone`
  - `crates/spelaionssh-core/tests/agents_access.rs: approval_in_the_app_is_a_servers_alone_and_turning_it_off_on_a_guarded_one_asks_twice`
  - `crates/spelaionssh-core/tests/agents_access.rs: an_approval_the_caller_never_saw_is_not_lost_with_another_change`
  - `crates/spelaionssh-core/tests/approval.rs: approval_alone_gives_agents_nothing`
  - `apps/desktop/scripts/agents.test.mjs: approval in the app is a server's box alone, and turning it off on a guarded one asks twice`
- With no app running, nothing runs: the call is refused with what to do, and nothing connects
  to the server.
  - `crates/spelaionssh-core/src/approval/tests.rs: with_no_app_nothing_is_approved`
  - `crates/spelaionssh-core/tests/approval.rs: with_no_app_a_call_on_a_server_that_asks_never_reaches_it`
- With an app that does not answer in time, nothing runs either: the call is refused with a
  reason of its own, for the agent and the audit, and nothing of the call was sent.
  - `crates/spelaionssh-core/src/approval/tests.rs: an_app_that_does_not_answer_in_time_is_slow_and_gets_nothing_of_the_call`
  - `crates/spelaionssh-core/src/approval/tests.rs: an_app_with_no_room_for_one_more_call_is_slow_too`
  - `crates/spelaionssh-core/tests/approval.rs: an_app_that_does_not_answer_in_time_is_said_as_one_and_nothing_runs`
- Only the person's approval of that very call lets it through; a refusal runs nothing. The
  request and the answer are audited (`approve_in_app`) before the call's own entry and its
  result.
  - `crates/spelaionssh-core/src/approval/tests.rs: the_persons_answer_goes_to_the_request_it_was_for`
  - `crates/spelaionssh-core/tests/approval.rs: only_the_persons_approval_lets_a_call_reach_the_server`
  - `crates/spelaionssh-mcp/tests/approval.rs: a_call_waits_for_the_persons_answer_and_only_an_approval_lets_it_through`
- What runs is what the person was asked about, as things are when they answer. After the
  yes, the files are read again, whichever process changed them, and the call passes the same
  checks: it is refused, and nothing reaches any server, when agents may no longer do it
  there, when the server resolves to anything else (its host, port, user, way to log in,
  route or any other setting), when a pod's cluster entry leads anywhere else, or when its team
  folder is closed, no longer trusted or changed. The same holds for a command and a file
  written, on the server, in a container or in a pod, and for input typed into an agent's shell, which is closed then: it is a shell on the server as it was. The refusal is audited
  before the reply, in a fixed text with nothing of the request. Approval turned off
  meanwhile neither lets a refused call through nor asks twice (ADR-039).
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_call_approved_after_its_access_was_taken_away_runs_nothing`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_call_approved_after_its_server_changed_runs_nowhere`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_call_approved_after_its_folder_lost_its_trust_runs_nothing`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_call_in_a_pod_approved_after_its_cluster_entry_changed_runs_nowhere`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_call_runs_once_approved_when_only_what_it_is_not_about_changed`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_shell_that_changed_while_its_input_waited_is_closed`
  - `crates/spelaionssh-mcp/tests/approval.rs: an_approval_after_the_access_was_taken_away_runs_nothing`
- No answer within the person's wait (`approval_wait_seconds`: two minutes unless they say
  another, from 10 seconds to 10 minutes) is a refusal, and an approval that comes afterwards
  runs nothing. The app keeps the question open for the longest wait, and no longer than 11
  minutes.
  - `crates/spelaionssh-core/tests/approval.rs: a_call_waits_as_long_as_the_persons_file_says`
  - `crates/spelaionssh-core/src/approval/tests.rs: the_app_keeps_the_longest_wait_open`
  - `crates/spelaionssh-core/src/approval/tests.rs: no_answer_in_time_is_refused_and_a_late_approval_runs_nothing`
  - `crates/spelaionssh-core/tests/approval.rs: no_answer_within_the_time_runs_nothing`
- A call the client withdraws (it cancels the call, or closes the server's input) closes its
  question and is audited as withdrawn; an approval that comes afterwards, or at the same
  moment as the withdrawal, runs nothing.
  - `crates/spelaionssh-core/src/approval/tests.rs: a_withdrawn_call_closes_its_question_and_an_approval_afterwards_runs_nothing`
  - `crates/spelaionssh-core/src/approval/tests.rs: an_approval_that_comes_with_the_withdrawal_runs_nothing`
  - `crates/spelaionssh-core/tests/approval.rs: a_call_withdrawn_before_the_answer_runs_nothing_even_approved_afterwards`
  - `crates/spelaionssh-mcp/tests/approval.rs: a_call_the_client_cancels_is_withdrawn_and_an_approval_afterwards_runs_nothing`
  - `crates/spelaionssh-mcp/tests/approval.rs: a_client_that_goes_away_withdraws_its_call_at_once`
- An app that closes while a call waits approves nothing, and takes its key with it.
  - `crates/spelaionssh-core/src/approval/tests.rs: an_app_that_closes_mid_request_approves_nothing_and_takes_its_key`
- One question at a time per server, its containers included, and per cluster entry: a second
  call while one waits is refused at once, and never asked. At most five wait in all, counted by
  the app across every `spelaionssh mcp`: a sixth is refused, saying so.
  - `crates/spelaionssh-core/src/approval/tests.rs: a_servers_containers_wait_with_it_and_a_cluster_entrys_pods_with_each_other`
  - `crates/spelaionssh-core/src/approval/tests.rs: a_sixth_call_is_refused_whichever_mcp_asks_until_one_is_answered`
  - `crates/spelaionssh-core/src/approval/tests.rs: a_second_request_on_a_server_while_one_is_open_is_refused_at_once`
  - `crates/spelaionssh-core/tests/approval.rs: a_second_call_on_the_server_while_one_waits_is_refused_and_not_asked`
- Both sides prove they hold the key before anything of the call crosses, and the key never
  crosses: an endpoint without it learns nothing of the call, and a client without it asks
  nothing. Every request and answer after that is sealed under a key of that connection alone
  and names its request: an answer for another request, forged, replayed from another
  connection or sent back is refused, and approves nothing. A line too long is refused before
  it is all read.
  - `crates/spelaionssh-core/src/approval/wire.rs: an_endpoint_without_the_key_is_caught_before_anything_of_the_call_is_sent`
  - `crates/spelaionssh-core/src/approval/wire.rs: a_client_without_the_key_is_refused_by_the_app`
  - `crates/spelaionssh-core/src/approval/wire.rs: a_frame_forged_replayed_from_another_connection_or_sent_back_is_refused`
  - `crates/spelaionssh-core/src/approval/wire.rs: a_line_longer_than_the_limit_is_refused_before_it_is_all_read`
  - `crates/spelaionssh-core/src/approval/tests.rs: an_endpoint_without_the_key_gets_nothing_of_the_call`
  - `crates/spelaionssh-core/src/approval/tests.rs: an_answer_for_another_request_forged_or_replayed_approves_nothing`
  - `crates/spelaionssh-core/src/approval/tests.rs: a_client_that_does_not_prove_the_key_or_does_not_seal_its_request_asks_nothing`
- The app holds the endpoint as its first holder: a second program on the same address is
  refused and leaves the first one's key alone, and the agents page says this app does not
  answer there. The key is new at every start, prints as `***`, and each request's id is
  random.
  - `crates/spelaionssh-core/src/approval/endpoint.rs: a_second_holder_of_the_address_is_refused`
  - `crates/spelaionssh-core/src/approval/tests.rs: a_second_app_of_the_same_folder_is_refused_and_leaves_the_first_ones_key`
  - `crates/spelaionssh-core/src/approval/wire.rs: the_key_prints_as_stars_and_its_file_reads_back`
  - `crates/spelaionssh-core/src/approval/wire.rs: ids_are_random_and_of_one_form`
- For `send_input` the person sees the shell's screen as the agent last read it, and the
  approval holds for that screen: if it changed before the answer, nothing is sent and the
  agent is told. Approved input is typed; refused input is not.
  - `crates/spelaionssh-core/tests/agent_shells.rs: input_approved_in_the_app_holds_for_the_screen_the_person_saw`
- The card shows exactly what would run, takes no focus and has no default button, so a key
  typed into a terminal or a dialog never answers it; approved, the command runs and the agent
  gets its output; refused, it runs nothing. An open dialog does not hide the card, and one that
  closes never gives it the focus back.
  - `apps/desktop/scripts/approvalsPlace.test.mjs: the cards are in the dialog in front, and back in the page once it closes`
  - `apps/desktop/scripts/approvalsPlace.test.mjs: moving the cards gives them no focus, and takes it from nothing`
  - `apps/desktop/scripts/approvalsPlace.test.mjs: a dialog that closes never gives the focus back to a card`
  - `apps/desktop/smoke/run.mjs: an agent's command waits for the person's approval in the app: one approved, one refused; with a dialog open too; and every agent read-only or asked about (SSH-217, SSH-318, SSH-351)`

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
to get around it, against testing/docker's target or an SSH server of the test's own.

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
- A shell stays on the server it was opened on. At every input and every read of its screen, that
  server is compared with what the files say now, before anyone is asked: when the host, port,
  user, way to log in, route, ports to knock on, legacy algorithms or container are others, in the
  server's own file or in one it takes them from, the call is refused, nothing is typed on either
  server, and the shell is closed for good. A card never names one server for a shell on another.
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_shell_whose_server_became_another_one_is_closed_before_anyone_is_asked`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_shell_whose_team_server_was_changed_and_trusted_again_is_closed`
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_shell_opened_after_the_refusal_is_on_the_new_server`
- What changes none of that leaves the shell open, since a program may be running in it: the
  server's name, environment type, colors, sessions, forwards, files, tools and keep-alive, and a
  team folder with a `known_hosts` opened or closed. While a card waits, any change still refuses
  the call ("Approval in the app", above).
  - `crates/spelaionssh-core/tests/approval_recheck.rs: a_shell_stays_open_when_only_what_it_is_not_about_changed`
- Every call is audited before its result, a refused one too, and no screen is in the audit. A
  read is marked as data from a remote server, says it is the 40 lines on the screen and nothing
  else, and that `run_command` gives a command's whole output.
  - `crates/spelaionssh-mcp/tests/shells.rs: a_client_opens_types_into_reads_and_closes_a_shell_of_its_own`

## Every call is recorded before its result

- Every call the server answers, allowed or refused, is appended to the audit before its result is
  returned. If the entry cannot be written, the result is dropped. The one exception, for which no
  tool runs, is a call of over 16 MiB: "Not covered", below.
  - `crates/spelaionssh-core/tests/agents.rs: the_entry_is_written_before_the_result_is_returned`
  - `crates/spelaionssh-core/tests/agents.rs: no_result_is_returned_without_its_audit_entry`
- No program can change an entry, nor delete one without leaving a record of the clearing, short
  of dropping the store's own rules (ADR-038). That record says how many calls went and from when
  to when, and cannot be changed or deleted either.
  - `crates/spelaionssh-store/tests/audit.rs: no_program_can_change_or_delete_an_entry`
  - `crates/spelaionssh-store/tests/clearing.rs: no_program_deletes_an_entry_with_no_record_of_a_clearing`
  - `crates/spelaionssh-store/tests/clearing.rs: no_program_deletes_or_changes_the_record_of_a_clearing`
  - `crates/spelaionssh-store/tests/clearing.rs: no_program_replaces_an_entry_or_the_record_of_a_clearing`
- The person clears the audit from the app, whole, after it says how many calls go. The record and
  the deletion are one transaction, and a call recorded after the count stays. What went is not
  left in the store's file.
  - `crates/spelaionssh-store/tests/clearing.rs: a_clearing_that_fails_half_way_deletes_nothing_and_leaves_no_record`
  - `crates/spelaionssh-store/tests/clearing.rs: a_call_appended_after_the_count_stays_and_numbers_are_never_given_again`
  - `crates/spelaionssh-store/tests/clearing.rs: what_was_cleared_is_not_left_in_the_file_or_its_log`
  - `crates/spelaionssh-core/tests/audit_clear.rs: the_record_says_the_person_cleared_it_how_many_went_and_from_when_to_when`
- An agent has no way to clear it: no tool, listed or not, no command of the command line, and
  neither program calls the functions that do.
  - `apps/cli/tests/clearing.rs: no_tool_of_the_mcp_server_clears_the_audit`
  - `apps/cli/tests/clearing.rs: no_command_of_the_command_line_clears_the_audit`
  - `apps/cli/tests/clearing.rs: neither_the_mcp_server_nor_the_command_line_calls_the_clearing`
- The audit names the client of each call as that client named itself: in `initialize`, or in the
  request itself, where MCP 2026-07-28 lets a client leave `initialize` out. One that gives no name
  is "unknown client". It is the client's own word, which it can change from one request to the
  next, and nothing is decided by it.
  - `crates/spelaionssh-mcp/tests/undecodable.rs: a_client_that_never_says_initialize_is_named_as_each_request_names_it`
- The audit says which cluster entry, and which container or pod, a call ran in.
  - `crates/spelaionssh-store/tests/audit.rs: a_call_in_a_container_or_a_pod_says_where_it_ran`
- A call whose arguments do not decode, whatever the reason (a wrong type, a field missing, an
  encoding, a payload or an engine refused), records
  one refusal with its tool's name and a fixed reason; a call of a tool that does not exist
  records one with no name. Neither holds the arguments or what the decoder said of them. When
  the entry cannot be written, the reply says that and nothing else.
  - `crates/spelaionssh-mcp/tests/undecodable.rs: every_tool_call_that_does_not_decode_is_audited_once_without_the_payload`
  - `crates/spelaionssh-mcp/tests/undecodable.rs: a_call_that_does_not_decode_and_cannot_be_recorded_says_only_that`
  - `crates/spelaionssh-mcp/tests/files.rs: malformed_tool_arguments_are_audited_once_without_the_payload`
- A call `rmcp` refuses by itself, before any code of ours, records one refusal too, before the
  reply: one without a call's shape (arguments that are not an object, a name that is not a text),
  one whose `_meta` names a version the server does not speak or leaves out what its version
  requires, and one sent before `initialize` without all of it. It has its tool's name when it is
  one of ours, the fixed reason "the protocol refused the call before its tool", and nothing else of
  the request but the client's name (ADR-044).
  - `crates/spelaionssh-mcp/tests/undecodable.rs: a_call_rmcp_refuses_for_its_meta_or_before_initialize_is_audited_once`
  - `crates/spelaionssh-mcp/tests/undecodable.rs: every_tool_call_that_does_not_decode_is_audited_once_without_the_payload`
- No call has two entries, nor is one answered with none, when a client uses an id again before its
  answer. One whose id was answered with an error before its tool had it is recorded as refused, and
  does not run.
  - `crates/spelaionssh-mcp/tests/undecodable.rs: ids_used_again_before_their_answer_leave_one_entry_for_each_call`
  - `crates/spelaionssh-mcp/src/audited.rs: a_call_answered_while_rmcp_holds_it_is_recorded_before_the_reply_and_never_runs`
  - `crates/spelaionssh-mcp/src/audited.rs: a_call_its_tool_took_has_no_entry_of_ours_whatever_the_reply_says`
- Host file reads check the byte limit again as content arrives. Directory reads stop on the
  first excess entry. A 60-second deadline includes opening the route and receiving the result.
- A file read opens only a regular file, judged by what a link points at, as the open follows
  it: a link to a file reads, and a link to a device or a folder is refused before anything is
  opened, over SFTP and over commands.
  - `crates/spelaionssh-mcp/tests/files.rs: read_file_follows_a_link_to_a_file_and_refuses_one_to_a_device_or_a_folder`
- An entry says which run of the server the call came to and how long it took. Both are known
  when it is appended, so the entry is still written once, before the result, and never changed.
  - `crates/spelaionssh-core/tests/audit_export.rs: every_entry_of_a_run_has_its_session_and_how_long_the_call_took`
- The person can export what the page's filters keep. In the CSV, what an agent wrote never
  starts a cell that a spreadsheet would run as a formula.
  - `crates/spelaionssh-core/src/audit_export.rs: a_cell_a_spreadsheet_would_run_is_made_harmless`
  - `crates/spelaionssh-core/tests/audit_export.rs: a_csv_has_what_the_filters_keep_and_no_cell_a_spreadsheet_runs`
- The person reads the audit in the app, filtered by server, tool and outcome.
  - `crates/spelaionssh-store/tests/audit.rs: entries_are_filtered_by_connection_tool_and_outcome`
  - `crates/spelaionssh-core/tests/agents_access.rs: the_audit_is_read_by_connection_tool_and_outcome`

## While an update of the app is installed, no call starts (SSH-428)

On Windows the installer closes the agents' server that the app set up, which is the app's own
program. The app and that server tell each other by the locks of two empty files in the personal
folder, which say that agents are doing something and nothing else: not what, nor on which server.

- The person is told that agents are doing something before the installer cuts it, and asked again if
  it started after they answered. Nothing waits for it to end.
  - `apps/desktop/src-tauri/src/update.rs: what_an_agent_runs_is_asked_about_and_never_waited_for`
  - `apps/desktop/src-tauri/src/update.rs: what_an_agent_starts_during_the_download_is_asked_about_with_the_rest`
- From the app's last look to the end every tool is refused, with the reason and its audit entry,
  and what was under way goes on until the installer closes it. If the update is not installed,
  calls start again.
  - `apps/desktop/src-tauri/tests/agents_work.rs: the_app_sees_what_an_agent_runs_and_lets_nothing_start_while_it_updates`
  - `apps/desktop/src-tauri/src/update.rs: no_call_of_an_agent_starts_from_the_last_look_until_the_installation_is_over`
  - `crates/spelaionssh-core/src/agents_work.rs: no_call_starts_unseen_however_they_cross`
  - `crates/spelaionssh-core/src/agents_work.rs: the_app_waits_for_a_start_that_is_half_way`
- The app ends just before the installer closes the agents' server. A mark in the personal folder, a
  file with the time and nothing else, refuses calls between the two. It counts for two minutes at
  most, so an installer that comes to nothing does not leave agents refused.
  - `crates/spelaionssh-core/src/agents_work.rs: no_call_starts_between_the_end_of_the_app_and_the_installer`
  - `crates/spelaionssh-core/src/agents_work.rs: an_installer_that_came_to_nothing_stops_agents_for_a_while_only`
  - `apps/desktop/src-tauri/src/update.rs: agents_are_kept_out_once_the_app_ends_for_the_installer`
- The person is not asked to approve a call that arrives meanwhile, and one they were being asked
  about does not run if they say yes then.
  - `crates/spelaionssh-mcp/tests/approval.rs: while_an_update_is_installed_nobody_is_asked_and_what_was_approved_does_not_run`
- A shell of an agent counts for as long as it is open, with no call under way too, and nothing is
  typed into it meanwhile.
  - `crates/spelaionssh-mcp/tests/shells.rs: a_shell_is_under_way_for_the_app_until_it_closes`
- The command line's `spelaionssh mcp` is another program, which the installer leaves alone: its
  calls are neither told nor refused.
  - `apps/cli/tests/agents_work.rs: an_update_of_the_app_does_not_stop_the_agents_of_the_command_line`

## Setting up an AI client gives no access (SSH-300)

The app writes its own entry in an AI client's configuration, a file of another program that may
hold other servers' tokens.

- Nothing is written but the change the person was shown: a file that changed since, also at the
  last moment, stays as it is.
  - `crates/spelaionssh-config/tests/mcp_clients.rs: a_change_that_was_not_the_one_shown_is_not_written`
- Only our own entry changes: every other byte stays, comments and order included.
  - `crates/spelaionssh-config/tests/mcp_clients.rs: claude_code_gets_our_entry_and_every_other_byte_stays`
  - `crates/spelaionssh-config/tests/mcp_clients.rs: codex_gets_our_table_and_every_other_byte_stays`
  - `crates/spelaionssh-config/tests/mcp_clients.rs: an_entry_of_ours_changes_only_its_command_and_arguments`
- No other value of the file is shown, and no error says any of it.
  - `crates/spelaionssh-config/tests/mcp_clients.rs: the_change_shown_has_no_value_but_our_own`
  - `crates/spelaionssh-config/tests/mcp_clients.rs: a_file_that_is_not_right_is_never_written_and_what_is_said_quotes_nothing_of_it`
- It gives agents no server, and no tool of theirs reaches it.
  - `crates/spelaionssh-config/tests/mcp_clients.rs: setting_a_client_up_gives_agents_nothing`
  - `crates/spelaionssh-mcp/tests/client.rs: no_tool_sets_up_an_ai_client`

## Not covered

- **A message that is not a request the server can answer:** a line that is not JSON, a
  `tools/call` whose `params` is not an object, a notification. `rmcp` answers none of them as a
  call and none is audited.
  - `crates/spelaionssh-mcp/tests/undecodable.rs: what_is_not_a_call_the_server_answers_leaves_no_entry`
- **A `tools/call` of over 16 MiB.** `rmcp` drops the line and answers `-32600` when it could read
  the id, before any code of ours, so it is not audited. No tool runs.
  - `crates/spelaionssh-mcp/tests/undecodable.rs: a_call_of_over_16_mib_runs_no_tool_and_is_not_audited`
- **What the account can do.** Restricting it is the person's, on the server.
- **A server's file written by hand, or by another program, in the person's own folder.** The app
  does not create it, so it gets the access given at its path, if any. Until then the path is in the
  Security page's list of access with no server, where the person can remove it. A team folder's
  file is different: a new one waits for the person's review, which removes what was left.
- **What a program running as the person does to the audit's file.** It can drop the store's rules
  or delete the file. It can also write a record of a clearing itself and then delete, and what a
  clearing kept (a call recorded while the dialog was open) can be deleted under that clearing's
  record, which does not count it. In the last two a record stays, but what it says is not proof.
- **What the agent does with what it reads.** SpelaionSSH marks output as data and bounds it;
  it cannot make a model ignore it.
- **The machine the MCP server runs on.** It runs as the person, reads their personal folder
  and their keychain like the app; another program running as them is out of scope.
- **A remote client of the approval pipe.** The app creates the pipe refusing remote clients
  (`reject_remote_clients`); one machine cannot connect to it from another, so no test does.
  The key holds anyway: a client that does not prove it asks nothing.
- **Another program running as the person and the approval key.** It can read
  `ssh/approval.key` and answer as the app would, as it can read the keychain: the machine the
  MCP server runs on is out of scope (above).
- **A client that stops waiting without saying so.** It cannot be told apart from one still
  waiting: what the person approves then runs, and its result goes to the client.
- **Whether a program turned echo off.** It cannot be observed over SSH (the terminal's modes
  live on the server); the audit judges by the screen, and in doubt leaves the text out. A
  program that echoes what is typed at it, a secret included, puts it on the screen and so in
  the audit: give the agent's account what it needs without a password, or not at all.
- **A host key no longer trusted under an open shell.** Keys are checked when a connection is
  made. A shell already open stays open when its server's key, or a jump server's, is revoked or
  removed from a `known_hosts` afterwards, as the person's own sessions do; so it does when the
  host's name leads to another address by then. A team server's shell is closed at a call made
  while its folder waits to be trusted again. Turning shells off for the server, or making every
  agent read-only, closes any at its next call.
- **What scrolled off an agent's shell.** The screen copy keeps no history; `run_command` is the
  tool for a command's whole output.
- **A list of allowed commands.** It does not exist, and would be a convenience, not a barrier.
