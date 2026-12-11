#!/usr/bin/env bash
set -euo pipefail
app=${1:?Usage: check-cli.sh EXECUTABLE}
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(python3 "$root/scripts/version.py" --check)
test "$("$app" --version)" = "Office363 $version"
"$app" --help | tee /tmp/office363-help.txt
grep -q 'Usage:' /tmp/office363-help.txt
grep -q 'O365HomePremRetail' /tmp/office363-help.txt
grep -q -- '--update' /tmp/office363-help.txt
"$app" --check | tee /tmp/office363-check.txt
grep -q 'ready=true' /tmp/office363-check.txt
