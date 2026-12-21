#!/usr/bin/env bash
# Idempotent environment bootstrap for Janus (used by .agents/environment.json).
# Pre-downloads checksum-verified oxlint, oxfmt, and hadolint via curl (which trusts
# system CA bundles behind TLS-inspecting proxies), configures git hooks via
# `cargo xtask setup`, and pre-fetches locked Cargo dependencies.
set -euo pipefail

OXLINT_VERSION="1.98.0"
OXFMT_VERSION="0.83.0"
HADOLINT_VERSION="2.12.0"

local_bin="${HOME}/.local/bin"
mkdir -p "${local_bin}"

if [ -f "${HOME}/.bashrc" ]; then
  sed -i '/case \$- in/,/esac/d' "${HOME}/.bashrc" 2>/dev/null || true
fi
path_export='export PATH="$HOME/.local/bin:$PATH"'
touch "${HOME}/.bashrc"
grep -qxF "${path_export}" "${HOME}/.bashrc" || echo "${path_export}" >>"${HOME}/.bashrc"
export PATH="${local_bin}:${PATH}"

resolve_xtask_cache_root() {
  if [ -n "${JANUS_XTASK_CACHE_DIR:-}" ]; then
    printf '%s' "${JANUS_XTASK_CACHE_DIR}"
  elif [ -n "${XDG_CACHE_HOME:-}" ]; then
    printf '%s/janus-xtask/tools' "${XDG_CACHE_HOME}"
  else
    printf '%s/.cache/janus-xtask/tools' "${HOME}"
  fi
}

scratch_directory="$(mktemp -d)"
trap 'rm -rf "${scratch_directory}"' EXIT

install_oxc_tool() {
  local name="$1" version="$2" tag_prefix="$3" triple="$4" expected_sha256="$5"

  if command -v "${name}" >/dev/null 2>&1 && "${name}" --version 2>/dev/null | grep -Fq "${version}"; then
    return 0
  fi

  local cache_root target_directory target_binary
  cache_root="$(resolve_xtask_cache_root)"
  target_directory="${cache_root}/${name}-${version}-${triple}"
  target_binary="${target_directory}/${name}"

  if [ -x "${target_binary}" ]; then
    ln -sfn "${target_binary}" "${local_bin}/${name}"
    return 0
  fi

  local extract_directory archive_path url
  extract_directory="${scratch_directory}/${name}"
  mkdir -p "${extract_directory}"
  archive_path="${extract_directory}/${name}.tar.gz"
  url="https://github.com/oxc-project/oxc/releases/download/${tag_prefix}${version}/${name}-${triple}.tar.gz"

  curl -fsSL -o "${archive_path}" "${url}"
  printf '%s  %s\n' "${expected_sha256}" "${archive_path}" | sha256sum -c - >/dev/null
  tar -xzf "${archive_path}" -C "${extract_directory}"
  mkdir -p "${target_directory}"
  install -m 0755 "${extract_directory}/${name}-${triple}" "${target_binary}"
  ln -sfn "${target_binary}" "${local_bin}/${name}"
}

install_hadolint() {
  local architecture="$1" expected_sha256="$2"

  if command -v hadolint >/dev/null 2>&1 && hadolint --version 2>/dev/null | grep -Fq "${HADOLINT_VERSION}"; then
    return 0
  fi

  local download_path url target_binary
  download_path="${scratch_directory}/hadolint"
  url="https://github.com/hadolint/hadolint/releases/download/v${HADOLINT_VERSION}/hadolint-Linux-${architecture}"
  target_binary="${local_bin}/hadolint"

  curl -fsSL -o "${download_path}" "${url}"
  printf '%s  %s\n' "${expected_sha256}" "${download_path}" | sha256sum -c - >/dev/null
  install -m 0755 "${download_path}" "${target_binary}"
}

if [ "$(uname -s)" = "Linux" ]; then
  case "$(uname -m)" in
    x86_64 | amd64)
      install_oxc_tool "oxlint" "${OXLINT_VERSION}" "oxlint_v" "x86_64-unknown-linux-gnu" \
        "d2164b6549c2caf308ea755ca5aeab486fe7a0132e1bdc7f29d5f9423d1c559f"
      install_oxc_tool "oxfmt" "${OXFMT_VERSION}" "oxfmt_v" "x86_64-unknown-linux-gnu" \
        "a5c76f580e4f57e4a853af57b6d4d8a217b1be25ad1736f5887fd64b62cd7df9"
      install_hadolint "x86_64" \
        "56de6d5e5ec427e17b74fa48d51271c7fc0d61244bf5c90e828aab8362d55010"
      ;;
    aarch64 | arm64)
      install_oxc_tool "oxlint" "${OXLINT_VERSION}" "oxlint_v" "aarch64-unknown-linux-gnu" \
        "4698e95af76f890d10b1f0df689eec041071329cfc71520e9d4fb358ff9f88fc"
      install_oxc_tool "oxfmt" "${OXFMT_VERSION}" "oxfmt_v" "aarch64-unknown-linux-gnu" \
        "d5b0030d10f176c8cef7ebdab6a8c872f56e2290814cf19b05fa73a2b353ffb3"
      install_hadolint "arm64" \
        "5798551bf19f33951881f15eb238f90aef023f11e7ec7e9f4c37961cb87c5df6"
      ;;
  esac
fi

cargo xtask setup
cargo fetch --locked
