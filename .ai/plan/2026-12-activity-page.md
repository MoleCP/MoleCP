# Activity page: filters, tasks, actions, day overview, undo
Status: done in code 2026-12-29 (ADR 0087). Mockup: `mockups/activity-page.html`.

## Goal
User (2026-12-27, translated): "Make 5 proposals to improve and extend the Activity page", then mockups, then (2026-12-29)
"implement all of it like this in one PR".

## Built
1. Quick filters (Problems, Running, Writes, Changes), the red badge leads to its calls, search in error texts, a day is
   searched as a whole.
2. List / Tasks: one row per task as the coding agent reported it, else per session.
3. Actions at the call: why it was refused, End AI Access, Block / Allow Again, Let It Ask Again, Add Data Rule…, Open
   Connection, Stop All; the same in the right-click menu.
4. Overview of a past day: calls per hour, busiest targets, slowest calls, answers per assistant, a repeated request.
5. Before / after of an applied change with Undo and Apply Again (connections).

## Where
Rust: `catalog/src/mcp_log.rs` (entry fields, filter, overview), `catalog/src/ai_access.rs` (ended connections, refusals),
`core/src/proposal.rs` (`merge`, `revert`), `data/src/config_undo.rs`, `data/src/mcp_log.rs`, `data/src/control.rs`.
Web view: `lib/activity*.ts`, `lib/ruleSuggestions.ts`, `components/activity/`, `views/mcp/McpActivity.vue`,
`stores/mcpActivity.ts`.

## Verification
Unit and self-test cases of the pure parts, `config_changes::an_applied_change_can_be_undone`,
`control_mcp::activity_log_knows_task_connection_and_refusal`, `tests/unit/activity.spec.ts`, `tests/ui/activity.spec.ts`.
Not tested here: the real app window with a real assistant and its hooks.
