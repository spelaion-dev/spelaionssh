# The test proxies: SOCKS5 (Dante) on 1080 and HTTP CONNECT (tinyproxy) on 3128, both with
# the user "proxyuser" and the password "proxy-pass"; and the same two without authentication
# on 1081 and 3129. After SpelaionDB's testing/docker/proxy.
FROM alpine:3.22

RUN apk add --no-cache dante-server tinyproxy \
 # Dante checks SOCKS usernames and passwords against the system's.
 && adduser -D -H -s /sbin/nologin proxyuser \
 && echo 'proxyuser:proxy-pass' | chpasswd

COPY sockd.conf sockd-open.conf /etc/
COPY tinyproxy.conf tinyproxy-open.conf /etc/tinyproxy/

EXPOSE 1080 1081 3128 3129
CMD ["/bin/sh", "-c", "tinyproxy -d -c /etc/tinyproxy/tinyproxy.conf & tinyproxy -d -c /etc/tinyproxy/tinyproxy-open.conf & sockd -f /etc/sockd-open.conf -p /run/sockd-open.pid & exec sockd -f /etc/sockd.conf -p /run/sockd.pid"]
