# 0055 The user's own setup and servers are read only on request
**Status:** accepted (2026-12-03)
**Context:** The user (2026-12-03, translated): "I'd like to do without scanning a user's computer / server without
(further) consent or without them noticing" – and "always ask for consent". Reviewing the setup wizard mockups showed
that the app already did it in one place: every load of the Settings payload and of the connections editor listed
`~/.ssh` (`ssh_state::private_keys`, file names with a `.pub` next to them) to fill the key menu, although the user
had only opened a window. The mockups also proposed probing a server for databases during the test login. Acceptance
of a tool that handles colleagues' keys depends on it doing nothing behind their back.
**Decision:**
- The app lists or reads the user's own setup – `~/.ssh` (keys), `~/.ssh/config` and the files it includes – only
  after a click that names exactly that ("Show keys in ~/.ssh", "Read ~/.ssh/config"), **every time**: no remembered
  consent, no setting that turns it on for good. What was read is used for that one action (the menu, the import
  list) and not kept.
- The key menu (`KeyFileField`: Settings → Identities, connection editor, mount endpoint) offers "Choose key file…"
  (the system file dialog) and "Show keys in ~/.ssh" (command `list_ssh_keys`); the settings and editor payloads carry
  no key list any more. Private keys are never read – only names, the type from the `.pub`.
- Nothing is probed on a server beyond what the user started: Test Login (a click) runs `exit` / the SFTP check as
  before; a database or service scan of a server is not built.
- Not affected: the app's own files, paths the user entered or picked (a configured key file, a chosen folder),
  checking that a tool exists (Requirements), and the SSH export, which works on `~/.ssh/config` because the user
  opened it to write there.
**Consequences:** The key menu is empty until the click – one extra click for users who pick a key from it. New
features that need data from the user's machine or a server get an explicit button and say what is read next to it.
**Rejected:** remembering the consent once given (the user wants to be asked every time); a scan of the server's
listening ports to suggest database modules (looks like a port scan, may alarm the server's admins).
