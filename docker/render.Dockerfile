# kwant on Render (render.yaml). Render mounts its persistent disk on /data, and a fresh disk
# may belong to root, while kwnt runs as uid 10001. So this starts as root only long enough to
# hand /data to kwnt, then runs kwnt as uid 10001. Nothing is compiled: it is the released image.
FROM ghcr.io/alexsergivan/kwnt:0.12.28@sha256:a1602867c4878a0c5de00ff9bc887d8f641fdb39b9c8e7b8941935c2584420d9
USER root
COPY render-entrypoint.sh /usr/local/bin/kwnt-render-entrypoint
RUN chmod 755 /usr/local/bin/kwnt-render-entrypoint
ENTRYPOINT ["/usr/local/bin/kwnt-render-entrypoint"]
CMD ["kwnt", "serve"]
