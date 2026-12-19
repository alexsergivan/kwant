# kwant on Render (render.yaml). Render mounts its persistent disk on /data, and a fresh disk
# may belong to root, while kwnt runs as uid 10001. So this starts as root only long enough to
# hand /data to kwnt, then runs kwnt as uid 10001. Nothing is compiled: it is the released image.
FROM ghcr.io/alexsergivan/kwnt:0.12.25@sha256:a68ff75c156c6584357717ff928d36ed8ff7de3bd9b395806554e5c924935849
USER root
COPY render-entrypoint.sh /usr/local/bin/kwnt-render-entrypoint
RUN chmod 755 /usr/local/bin/kwnt-render-entrypoint
ENTRYPOINT ["/usr/local/bin/kwnt-render-entrypoint"]
CMD ["kwnt", "serve"]
