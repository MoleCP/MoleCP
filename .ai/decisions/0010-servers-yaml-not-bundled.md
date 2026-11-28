# 0010 servers.yaml is shipped separately, not bundled
**Status:** accepted
**Context:** A bundled copy is overwritten on updates and cannot be edited; edits in the Servers tab must persist.
**Decision:** The app contains no server list. `servers.yaml` stays in the repo and is sent along; first start opens
the Servers tab → Import → Save to `~/Library/Application Support/MoleCP/servers.yaml` (or the file chosen
in Settings, e.g. the repo file on the maintainer's Mac).
**Consequences:** Updates of the server list are distributed as files and imported (Merge/Replace).
