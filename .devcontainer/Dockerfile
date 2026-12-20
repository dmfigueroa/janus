FROM docker.io/library/rust:1.94.0-bookworm

SHELL ["/bin/bash", "-o", "pipefail", "-c"]

# hadolint ignore=DL3008
RUN apt-get update \
  && apt-get install -y --no-install-recommends procps \
  && rm -rf /var/lib/apt/lists/*

WORKDIR /tmp
ARG HADOLINT_VERSION=2.12.0
ARG OXLINT_VERSION=1.98.0
ARG OXFMT_VERSION=0.83.0
RUN arch="$(dpkg --print-architecture)" \
  && case "$arch" in \
    amd64) \
      hadolint_arch=x86_64; \
      oxc_triple=x86_64-unknown-linux-gnu; \
      oxlint_sha=d2164b6549c2caf308ea755ca5aeab486fe7a0132e1bdc7f29d5f9423d1c559f; \
      oxfmt_sha=a5c76f580e4f57e4a853af57b6d4d8a217b1be25ad1736f5887fd64b62cd7df9 ;; \
    arm64) \
      hadolint_arch=arm64; \
      oxc_triple=aarch64-unknown-linux-gnu; \
      oxlint_sha=4698e95af76f890d10b1f0df689eec041071329cfc71520e9d4fb358ff9f88fc; \
      oxfmt_sha=d5b0030d10f176c8cef7ebdab6a8c872f56e2290814cf19b05fa73a2b353ffb3 ;; \
    *) echo "Unsupported architecture: $arch" >&2; exit 1 ;; \
  esac \
  && curl -fsSLO "https://github.com/hadolint/hadolint/releases/download/v${HADOLINT_VERSION}/hadolint-Linux-${hadolint_arch}" \
  && curl -fsSLO "https://github.com/hadolint/hadolint/releases/download/v${HADOLINT_VERSION}/hadolint-Linux-${hadolint_arch}.sha256" \
  && sha256sum -c "hadolint-Linux-${hadolint_arch}.sha256" \
  && mv "hadolint-Linux-${hadolint_arch}" /usr/local/bin/hadolint \
  && chmod +x /usr/local/bin/hadolint \
  && rm -f "hadolint-Linux-${hadolint_arch}.sha256" \
  && curl -fsSL -o oxlint.tar.gz "https://github.com/oxc-project/oxc/releases/download/oxlint_v${OXLINT_VERSION}/oxlint-${oxc_triple}.tar.gz" \
  && printf '%s  oxlint.tar.gz\n' "$oxlint_sha" | sha256sum -c - \
  && tar -xzf oxlint.tar.gz "oxlint-${oxc_triple}" \
  && mv "oxlint-${oxc_triple}" /usr/local/bin/oxlint \
  && chmod +x /usr/local/bin/oxlint \
  && rm -f oxlint.tar.gz \
  && curl -fsSL -o oxfmt.tar.gz "https://github.com/oxc-project/oxc/releases/download/oxfmt_v${OXFMT_VERSION}/oxfmt-${oxc_triple}.tar.gz" \
  && printf '%s  oxfmt.tar.gz\n' "$oxfmt_sha" | sha256sum -c - \
  && tar -xzf oxfmt.tar.gz "oxfmt-${oxc_triple}" \
  && mv "oxfmt-${oxc_triple}" /usr/local/bin/oxfmt \
  && chmod +x /usr/local/bin/oxfmt \
  && rm -f oxfmt.tar.gz
