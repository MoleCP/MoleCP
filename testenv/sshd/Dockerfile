# One small OpenSSH image for every SSH role of the test environment (jump host, database hosts, multi-database host,
# SFTP-only and SCP-only host). The role comes from environment variables, see entrypoint.sh.
FROM alpine:3.20

# openssh-client-common brings the server side of `scp -O` (the legacy protocol the app uses for SCP sources, ADR 0037)
# openssh-server-pam + google-authenticator + oathtool: the one-time code host (ssh-otp, sshd.pam with a TOTP PAM
# module; oathtool prints the current code for the setup check)
# sqlite: SQLite modules read on the server (ADR 0052) – sample database in ~/files/data/shop.db
# jq: the full mode of log modules (ADR 0062) – removed again on hosts with JQ=no (reduced mode on BusyBox tools)
RUN apk add --no-cache openssh-server openssh-sftp-server openssh-client-common \
    openssh-server-pam google-authenticator oath-toolkit-oathtool sqlite jq \
    # the database hosts share the MySQL socket folder of the database container (named volume); the folder must be
    # usable even if this container creates the volume first
    && mkdir -p /var/run/mysqld && chmod 1777 /var/run/mysqld \
    && rm -f /etc/ssh/ssh_host_*

COPY entrypoint.sh /entrypoint.sh
RUN chmod 0755 /entrypoint.sh

EXPOSE 22
ENTRYPOINT ["/entrypoint.sh"]
