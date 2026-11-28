# Add a server

Add to `../MoleCP-team/connections.yaml` (team file outside the repo, format: rules/40-connections.md): <name>,
group <group>, <forward(s): service + port on the server>, <optional: SFTP endpoint>.

- Take the hostname from the source the user names (the team's infrastructure repos; ask when in doubt) and say
  where it comes from.
- Pick the jump host matching the group (use the existing alias).
- Propose a local port (conventions in `.ai/rules/40-connections.md`; check collisions in the file and locally with
  `lsof`) and explain the choice.
- Keep the comments in the file (text edit instead of rewriting it).
- Check: `molecp-cli --print <name> --servers ../MoleCP-team/connections.yaml --user <user>` + `ssh -G`, no change to
  other hosts (`cmp` against before), `tests/regression.sh`.
