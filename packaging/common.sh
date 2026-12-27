# Shared by the packaging scripts; source it, do not run it.
# shellcheck shell=bash disable=SC2034  # the variables are used by the sourcing scripts

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
ENGINE=$(cd "$ROOT/../layerlens-engine" 2>/dev/null && pwd) || {
    echo "error: layerlens-engine must be checked out next to $ROOT (tag: $(cat "$ROOT/ENGINE_REV"))" >&2
    exit 1
}
CARGO_VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' "$ROOT/Cargo.toml")
# The version in file names; the release workflow sets it from the tag (for example 0.1.0-rc.1).
VERSION=${LAYERLENS_VERSION:-$CARGO_VERSION}
TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
DIST=${DIST_DIR:-$TARGET_DIR/packages}
STAGE=$TARGET_DIR/stage
ICONS=${ICON_DIR:-$ROOT/assets/icon}
mkdir -p "$DIST" "$STAGE"

need() {
    local f
    for f; do
        [[ -f $f ]] || { echo "error: missing $f" >&2; exit 1; }
    done
}

# build TARGET BIN...: a `dist` build of the named binaries.
build() {
    local target=$1 b args=()
    shift
    for b; do args+=(--bin "$b"); done
    (cd "$ROOT" && cargo build --profile dist --locked -p layerlens --target "$target" --target-dir "$TARGET_DIR" "${args[@]}")
}

# licenses DIR TRIPLE...: licence texts, notices and font licences of both repositories, and those of the crates in the binary.
licenses() {
    mkdir -p "$1/layerlens/fonts" "$1/layerlens-engine/fonts"
    cp "$ROOT"/LICENSE* "$ROOT"/NOTICE* "$1/layerlens/"
    cp "$ENGINE"/LICENSE* "$ENGINE"/NOTICE* "$1/layerlens-engine/"
    cp "$ROOT"/assets/fonts/licenses/* "$1/layerlens/fonts/"
    cp "$ENGINE"/crates/render/assets/*OFL* "$1/layerlens-engine/fonts/"
    local python=python3
    command -v python3 >/dev/null || python=python
    "$python" "$ROOT/packaging/third_party.py" "$ROOT/Cargo.toml" "${@:2}" > "$1/THIRD-PARTY.txt"
}

# render_template IN OUT: fills in @VERSION@, @BASE_VERSION@ and @DATE@.
render_template() {
    sed -e "s/@VERSION@/${VERSION//-/\~}/g" -e "s/@BASE_VERSION@/${VERSION%%-*}/g" \
        -e "s/@DATE@/$(date -u +%Y-%m-%d)/g" "$1" > "$2"
}
