# Second MySQL instance of the multi-database host (ssh-multidb): reachable only through its unix socket, logins only with
# auth_socket – MySQL compares the connecting process's OS user (SO_PEERCRED) with the MySQL user. Through an SSH
# socket forward that process is the user's sshd, so the SSH user is the database user (no password anywhere).
#
# auth_socket resolves the peer's uid by name in *this* container: the SSH users get the same uids here as in the
# ssh-multidb container (SSH_USERS "name:mode:uid" in compose.yaml).
FROM mysql:8.4

RUN echo 'pwuser:x:2001:2001::/nonexistent:/sbin/nologin' >> /etc/passwd \
    && echo 'pwuser:x:2001:' >> /etc/group \
    && echo 'dev:x:2002:2002::/nonexistent:/sbin/nologin' >> /etc/passwd \
    && echo 'dev:x:2002:' >> /etc/group
