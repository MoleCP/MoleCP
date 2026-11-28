# New feature

Feature: <description>

1. Ask back briefly only when a decision is really open; otherwise make a proposal.
2. Create a plan file `.ai/plan/<YYYY-MM>-<topic>.md` from the template (goal, decisions, steps, verification).
3. Read the relevant rules and decisions (`.ai/rules`, `.ai/decisions`), check the backlog (`.ai/plan/backlog.md`).
4. Implement, check (`rust/cargo test`, clippy, `npm run build`, `tests/regression.sh`), build (`rust/build.sh`),
   verify (CLI / `ssh -G` / screenshot without stealing the focus).
5. Update README + CHANGELOG; write new findings into rules/decisions/troubleshooting; set the plan status to done.
6. Summary for the user (in their language, German) incl. what could not be tested.
