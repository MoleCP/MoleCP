# 0008 sshfs in foreground, mount detected via mount table
**Status:** accepted
**Context:** With classic macFUSE, sshfs daemonizes after mounting and the parent exits. FUSE-T / newer macFUSE print
"daemonize requested after mount started; continuing in foreground" and never exit → app waited forever.
**Decision:** Always run `sshfs -f`, write output to a log file (`O_APPEND`, not a pipe), poll `getmntinfo` for the
mount point; the process keeps running as the mount daemon.
**Consequences:** Mounts survive app quit; unmount ends the sshfs process.
