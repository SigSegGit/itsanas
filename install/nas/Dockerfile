# ITSaNAS for a NAS, or anything else that runs containers: install/nas/README.md.
#
# Nothing is compiled here. The programs are those of a signed release, as
# .github/workflows/image.yml downloads and checks them, in bin/amd64 and
# bin/arm64 beside this file: what runs in the container is, byte for byte,
# what the release key signed.
FROM debian:bookworm-slim
# curl: the daily look for a newer release, which is announced and never
# installed in here.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
ARG TARGETARCH
COPY --chmod=755 bin/${TARGETARCH}/itsanas /usr/local/lib/itsanas/itsanas
COPY --chmod=755 itsanas.sh /usr/local/bin/itsanas
ENV ITSANAS_IMAGE=1 ITSANAS_UPDATES=notify MALLOC_ARENA_MAX=2
HEALTHCHECK --interval=5m --timeout=30s --start-period=10m CMD ["itsanas", "healthy"]
STOPSIGNAL SIGTERM
LABEL org.opencontainers.image.source="https://github.com/SigSegGit/itsanas" \
    org.opencontainers.image.title="ITSaNAS" \
    org.opencontainers.image.licenses="AGPL-3.0-or-later"
ENTRYPOINT ["/usr/local/bin/itsanas"]
CMD ["start"]
