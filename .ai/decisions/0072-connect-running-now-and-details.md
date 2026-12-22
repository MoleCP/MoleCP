# 0072 Connect: Running now, details pane, filter bar
**Status:** accepted (2026-12-22, with the user – three mockups shown first). Supersedes in 0061's addenda of 2026-12-19:
buttons on hover by default, "a detail view per connection" as rejected, the toolbar chips and the favorites rows.

**Context:** The user asked for a more user-friendly Connect page without losing features and wants the row icons
visible by default. Of the proposals A (clearer rows), B (running first) and C (list + details) all three were chosen
(translated): "Implement A, B and C. For B please with the option (eye menu) that it also shows up in the group. For C
only add the sidebar without compressing the Connect view. I'd like the sidebar as extra info."

**Decision:**
- **Rows:** buttons always (`ui.connectButtons` – only an explicit `hover` hides them), a missing module leaves its
  column empty (`connectUnavailable` – only `shown` draws the dashed button). Chip state = color **and** sign. Every
  message is a full-width line with its own actions (`ConnectMessages`); Try Again starts exactly the failed part.
- **Running now** (`connectRunning`, on): a block per connection, a line per module that is up or on its way. By
  default the connection leaves its group (`connectRunningInGroups`, off); the group keeps counting it, "Connect all"
  still includes it, and its title links to the option. The block therefore carries everything a row has: ☆, terminal,
  files, "…", the modules that are not up as chips, messages, the upload drop target.
- **Details pane** is an extra: nothing is only there. The list is never squeezed for it: the window gets wider by the
  pane (`widenCurrentWindow`, moved left if needed) and narrower again on close, unless the user resized it meanwhile;
  where the list would get below 680 px (maximized on a small screen, a tiling window manager) the pane lies over it.
  Open state lives in the page, not in the settings – the window starts at its normal size.
- **Filter bar** with counts: All / Active / Problems / Favorites and the kinds of `lib/activeKinds.ts`.
- **One implementation for all three places:** state and lines in `lib/connectState.ts`, menus and main action in
  `lib/connectMenus.ts`, sheets through `lib/connectActions.ts` (provide / inject), Recent shared with the panel
  (`lib/recent.ts`). No new backend command; the window permissions gained outer size / position, maximized /
  full screen, current monitor and set position.

**Rejected:** a compact list next to the pane (the user's explicit wish), a running connection in both places by
default (everything twice), remembering the open pane across starts (the main window is rebuilt at its default size).

## Addendum 2026-12-22: a click on the row toggles the details
**User (translated):** "I'd like the details on a left click on a free area; another left click closes them. The right
click option stays."
- `lib/rowClick.ts` decides what a free area is: no control, no click that only closes an open menu, no text selection,
  no second click of a double click. The name does the same as the free area.
- The open pane follows the **keyboard** focus only (`:focus-visible`): a mouse press focuses the row before its click,
  so the click always found its row "already shown" and would have closed the pane.

## Addendum 2026-12-22: no empty groups
**User (translated):** with the option off, empty groups can be left over – "I would remove those."
- A group without a row of its own (all its connections under Running now) is hidden, with the column titles when no
  group is left. Its counts and "Disconnect all" are gone meanwhile; the block and **End…** end the connections.
- The option is called **Show Running in Groups Too** (formerly "Running Connections Also in Their Group").
