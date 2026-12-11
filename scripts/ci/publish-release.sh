#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
assets=$(realpath "${1:?Usage: publish-release.sh RELEASE_ASSET_DIRECTORY}")
version=$(python3 "$root/scripts/version.py" --check)
python3 "$root/scripts/ci/check-release.py"
(cd "$assets" && sha256sum --check SHA256SUMS)
notes=$(mktemp)
trap 'rm -f "$notes"' EXIT
cat > "$notes" <<EOF
## Linux x86-64 downloads

Ready-to-use single-file packages for version **${version}** (no manual unpacking required):

- **Universal Linux (AppImage):** \`Office363_${version}_amd64.AppImage\`
- **Debian / Ubuntu:** \`Office363_${version}_amd64.deb\`
- **Fedora / RPM:** \`Office363-${version}-1.x86_64.rpm\`
- **Arch / CachyOS:** \`office363-${version}-1-x86_64.pkg.tar.zst\`
- **Checksums:** \`SHA256SUMS\`

All four packages share the same verified native binary. Installation, CLI version and visible installer startup were tested on Ubuntu 22.04, Fedora 45 and Arch Linux.
See the [successful package checks](https://github.com/${GITHUB_REPOSITORY}/actions/runs/${GITHUB_RUN_ID}).

Office363 is experimental. Automated checks do not validate Microsoft 365 sign-in, document editing or OneNote synchronization.
EOF
options=()
if [[ "${GITHUB_REF_TYPE:-}" == tag ]]; then
  options+=(--verify-tag)
fi
# gh stages the assets in a draft and publishes only after their uploads finish.
gh release create "v${version}" "$assets"/* \
  --repo "$GITHUB_REPOSITORY" --target "$GITHUB_SHA" \
  --title "Office363 ${version}" --generate-notes --notes-file "$notes" "${options[@]}"
