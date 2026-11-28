# 0006 Security-key PIN: at most one failed automatic attempt
**Status:** accepted
**Context:** A YubiKey has 8 PIN retries in total; at 0 it must be reset (keys lost). A heuristic "asked again within
3 s = rejected" misfired (jump host + target ask twice) and burnt 3 retries. ssh reports a wrong PIN as
"incorrect passphrase supplied".
**Decision:** A saved PIN is sent automatically only while no other automatic attempt is open; success is
`Authenticated to …`, failure only a non-debug `signing failed … -SK` line. A rejected value is never sent again and is
removed from the Keychain; unclear outcomes stop automatic attempts. No time-based heuristics.
**Consequences:** In rare cases (process died without outcome) the user confirms the PIN once more.
