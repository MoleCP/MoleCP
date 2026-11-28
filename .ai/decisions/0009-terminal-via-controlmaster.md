# 0009 Terminal sessions via a pre-authenticated ControlMaster
**Status:** accepted
**Context:** Opening a terminal required typing passphrase/PIN in the terminal. Reusing the tunnel connection would tie
shells to the tunnel lifetime.
**Decision:** On click the app starts `ssh -f -N -o ControlMaster=yes -o ControlPersist=3m` (auth via app askpass),
then the terminal runs ssh over the control socket (`ControlMaster=no`, `ClearAllForwardings=yes`).
**Consequences:** Independent of tunnels and of the app; closes 3 minutes after the last shell. Any process of the
user can use the socket while it exists (same as jump host masters).
**Rejected:** Multiplexing over the tunnel process (Disconnect would kill shells).
