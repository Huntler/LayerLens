#!/usr/bin/env bash
# Checks that a release tag (vX.Y.Z or vX.Y.Z-suffix) agrees with the Cargo version: the version is either the
# whole tag without "v", or, for a pre-release tag, its X.Y.Z part.
# Usage: check-version.sh TAG
set -euo pipefail
tag=${1:?usage: check-version.sh TAG}
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' "$root/Cargo.toml")
name=${tag#v}
if [[ $tag == v* && -n $version && ($version == "$name" || $version == "${name%%-*}") ]]; then
    echo "tag $tag agrees with Cargo version $version"
else
    echo "error: tag $tag does not agree with Cargo version '$version'" >&2
    exit 1
fi
