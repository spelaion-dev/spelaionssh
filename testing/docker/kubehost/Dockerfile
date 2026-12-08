# A host that has kubectl and reaches the test cluster (SSH-104, CONT-10): an OpenSSH server
# whose accounts each have their own kubeconfig, written at start (entrypoint.sh). kubectl is
# k3s's own binary, called as kubectl, so nothing is downloaded. Its accounts, all logging in
# with testing/docker's keys:
#   spelaion            the cluster's administrator
#   spelaion-reader     may read the namespace spelaion-apps only
#   spelaion-nokubectl  a PATH with no kubectl
FROM rancher/k3s:v1.31.4-k3s1 AS k3s

FROM alpine:3.22
COPY --from=k3s /bin/k3s /usr/local/bin/k3s
RUN apk add --no-cache openssh-server openssh-sftp-server \
 && ln -s k3s /usr/local/bin/kubectl \
 && for user in spelaion spelaion-reader spelaion-nokubectl; do \
      adduser -D -s /bin/sh "$user" && echo "$user:*" | chpasswd -e; \
    done \
 && rm -f /etc/ssh/ssh_host_*

COPY sshd_config /etc/ssh/sshd_config
COPY entrypoint.sh /etc/spelaion/entrypoint.sh

EXPOSE 22
CMD ["/bin/sh", "/etc/spelaion/entrypoint.sh"]
