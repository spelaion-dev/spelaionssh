# The test proxies: SOCKS5 (Dante) on 1080 and HTTP CONNECT (tinyproxy) on 3128, both with
# the user "proxyuser" and the password "proxy-pass". After SpelaionDB's testing/docker/proxy.
FROM alpine:3.22

RUN apk add --no-cache dante-server tinyproxy \
 # Dante checks SOCKS usernames and passwords against the system's.
 && adduser -D -H -s /sbin/nologin proxyuser \
 && echo 'proxyuser:proxy-pass' | chpasswd

COPY sockd.conf /etc/sockd.conf
COPY tinyproxy.conf /etc/tinyproxy/tinyproxy.conf

EXPOSE 1080 3128
CMD ["/bin/sh", "-c", "tinyproxy -d -c /etc/tinyproxy/tinyproxy.conf & exec sockd -f /etc/sockd.conf"]
