# A node or a prober of a test network in a container: README.md beside this file. The program is the Linux file of a release (or of a draft), not built here.
FROM ubuntu:24.04@sha256:168a88cc61bdd95c8f871e3903d4e0a525e340c2b28a70dadd6d1503ecc7c391
RUN apt-get update \
 && apt-get install -y --no-install-recommends libssl3t64 libstdc++6 ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd -u 10001 -M -s /usr/sbin/nologin jj \
 && mkdir /data && chown jj:jj /data && chmod 700 /data
COPY --chmod=755 jjnet /usr/local/bin/jjnet
USER jj
ENTRYPOINT ["/usr/local/bin/jjnet"]
