# 0014 Key errors are not PIN errors; a proven PIN is not deleted
**Status:** accepted (refines 0006)
**Context:** After a connection drop a colleague got "The saved PIN was rejected and has been removed" repeatedly
although the PIN in the Keychain was correct. The app treated every `signing failed … -SK` line with
"incorrect passphrase" **or "invalid format"** as a wrong PIN. OpenSSH reports every non-PIN FIDO error (touch timeout,
busy key, PIN blocked until re-plug) as "invalid format" – a stuck key after reconnects made the app delete the
correct PIN, and every following attempt failed again.
**Decision:** Only "incorrect passphrase" can mean a wrong PIN. "invalid format" shows a re-plug hint and keeps the PIN.
If a PIN that already logged in successfully in this app run is rejected, it stays in the Keychain, automatic attempts
stop and the dialog asks again (re-plug hint). After a tunnel failure caused by the shared jump master (mux errors) the
master is closed. The "at most one failed automatic attempt" rule of 0006 stays.
**Consequences:** A truly changed PIN needs one manual entry. Root cause of the colleague's case unconfirmed (no log).
