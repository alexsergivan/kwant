# kwant on Render (render.yaml). Render mounts its persistent disk on /data, and a fresh disk
# may belong to root, while kwnt runs as uid 10001. So this starts as root only long enough to
# hand /data to kwnt, then runs kwnt as uid 10001. Nothing is compiled: it is the released image.
FROM ghcr.io/alexsergivan/kwnt:0.12.15@sha256:1adffdddb8f24c759ec37cbe769271af4cbe1e261e4b8119fee04cecb45fde94
USER root
COPY render-entrypoint.sh /usr/local/bin/kwnt-render-entrypoint
RUN chmod 755 /usr/local/bin/kwnt-render-entrypoint
ENTRYPOINT ["/usr/local/bin/kwnt-render-entrypoint"]
CMD ["kwnt", "serve"]
