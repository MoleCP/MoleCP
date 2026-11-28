# Check hostnames

Compare all `host:` entries of the team file `../MoleCP-team/connections.yaml` (outside the repo) with the sources the
user names (the team's infrastructure repos; ask when in doubt).

- List hosts that were not found / differ (table old → new, source).
- Correct only unambiguous differences (canonical name according to the source); only report the rest.
- Keep the comments in the file; then show the config diff (`molecp-cli --print` before/after).
- Never add anything automatically that is not in connections.yaml.
