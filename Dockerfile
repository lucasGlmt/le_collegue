# syntax=docker/dockerfile:1
# The API and the administration app, in a single program. See the README.

FROM --platform=$BUILDPLATFORM node:26-alpine AS web
WORKDIR /web
COPY admin/web/package.json admin/web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY admin/web ./
RUN npm run build

FROM rust:1.100-alpine AS program
# For the C code of SQLite and of the encryption.
RUN apk add --no-cache build-base cmake perl
WORKDIR /src
COPY . .
# Lower this if the build runs out of memory: --build-arg JOBS=2
ARG JOBS=4
ARG TARGETARCH
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=target-$TARGETARCH,sharing=locked \
    cargo build --locked --profile container -p all-in-one --jobs $JOBS \
    && cp target/container/all-in-one /all-in-one \
    && mkdir /data

# Neither shell nor package manager: only certificates and time zones.
FROM gcr.io/distroless/static-debian13:nonroot
COPY --from=program /all-in-one /usr/local/bin/all-in-one
COPY --from=web /web/dist /srv/admin
COPY --from=program --chown=nonroot:nonroot /data /data

# Who can reach the ports is decided when publishing them.
ENV ALLOW_PUBLIC_ADDRESS=true \
    API_ADDRESS=0.0.0.0:3000 \
    ADMIN_ADDRESS=0.0.0.0:4000 \
    ADMIN_WEB_DIR=/srv/admin \
    API_DATABASE=/data/api.db \
    WORKSPACE_DIR=/data/workspace

WORKDIR /data
VOLUME /data
EXPOSE 3000 4000
HEALTHCHECK --interval=30s --timeout=10s --start-period=10s CMD ["all-in-one", "health"]
ENTRYPOINT ["all-in-one"]
