#!/bin/sh
# Build helper. Everything compiles inside the hhha-build Docker image
# (see Dockerfile), so the host only needs Docker.
#
#   ./build.sh image   build the Docker image (once, or after Dockerfile changes)
#   ./build.sh build   compile target/release/hhha
#   ./build.sh check   run clippy with warnings as errors
#   ./build.sh pak     compile and package dist/HHHA.pak.zip for NextUI/MinUI
#   ./build.sh deploy  compile and copy the binary + launch.sh to the Brick over SSH
#   ./build.sh log     print hhha's log from the Brick
#   ./build.sh shot [out.png]  screenshot of the Brick's screen (default target/shot.png)
#   ./build.sh run ... run a command in the build container (e.g. run cargo test)
#   ./build.sh ha-image  build the test image for the Home Assistant integration
#                        (ha/Dockerfile; once, or after it changes)
#   ./build.sh ha-test [pytest args]  run the integration's tests (ha/tests)
#
# deploy/log read the SSH target (e.g. root@brick.example) from $HHHA_DEVICE
# or from the untracked file .device.
set -eu
cd "$(dirname "$0")"

IMAGE=hhha-build
PLATFORM=linux/arm64
PAK=dist/HHHA.pak
HA_IMAGE=hhha-ha-test

in_docker() {
    # DOCKER_ARGS: extra `docker run` flags, e.g. "--network host -e FOO=bar".
    # shellcheck disable=SC2086
    docker run --rm --platform "$PLATFORM" \
        --user "$(id -u):$(id -g)" \
        -v "$PWD":/work -w /work \
        -e CARGO_HOME=/work/.cargo-home \
        ${DOCKER_ARGS:-} "$IMAGE" "$@"
}

# The repo is mounted read-only and pytest keeps no cache, so a test run
# leaves no files behind.
in_ha_docker() {
    # shellcheck disable=SC2086
    docker run --rm \
        --user "$(id -u):$(id -g)" \
        -v "$PWD":/work:ro -w /work \
        -e HOME=/tmp -e PYTHONPATH=/work -e PYTHONDONTWRITEBYTECODE=1 \
        ${DOCKER_ARGS:-} "$HA_IMAGE" "$@"
}

device() {
    target=${HHHA_DEVICE:-$(cat .device 2>/dev/null || true)}
    [ -n "$target" ] || { echo "set HHHA_DEVICE or create .device with user@host" >&2; exit 1; }
    echo "$target"
}
REMOTE_PAK=/mnt/SDCARD/Tools/tg5040/HHHA.pak
REMOTE_LOG=/mnt/SDCARD/.userdata/tg5040/logs/hhha.txt

# The device has no scp/sftp, so files are streamed through `cat`.
# config.json on the device is never touched.
push() {
    ssh "$2" "cat > '$REMOTE_PAK/$3.new' && chmod +x '$REMOTE_PAK/$3.new' && mv '$REMOTE_PAK/$3.new' '$REMOTE_PAK/$3'" < "$1"
}

case "${1:-build}" in
    image) docker build --platform "$PLATFORM" -t "$IMAGE" . ;;
    build) in_docker cargo build --release ;;
    check) in_docker cargo clippy --release -- -D warnings ;;
    pak)
        in_docker cargo build --release
        rm -rf dist
        mkdir -p "$PAK"
        cp target/release/hhha pak/launch.sh pak/config.example.json "$PAK"/
        chmod +x "$PAK/launch.sh" "$PAK/hhha"
        in_docker sh -c 'cd dist && zip -qr HHHA.pak.zip HHHA.pak'
        echo "Built dist/HHHA.pak.zip"
        ;;
    deploy)
        target=$(device)
        in_docker cargo build --release
        ssh "$target" "mkdir -p '$REMOTE_PAK'"
        push target/release/hhha "$target" hhha
        push pak/launch.sh "$target" launch.sh
        echo "Deployed to $target:$REMOTE_PAK"
        ;;
    log) ssh "$(device)" "cat '$REMOTE_LOG'" ;;
    shot)
        target=$(device)
        out=${2:-target/shot.png}
        mkdir -p "$(dirname "$out")"
        fb=/sys/class/graphics/fb0
        # The framebuffer holds several pages; "pan" says which one is on screen.
        geometry=$(ssh "$target" "cat $fb/modes $fb/stride $fb/pan" | tr '\n' ' ')
        width=$(echo "$geometry" | sed -E 's/^[^:]*:([0-9]+)x([0-9]+).*/\1/')
        height=$(echo "$geometry" | sed -E 's/^[^:]*:([0-9]+)x([0-9]+).*/\2/')
        stride=$(echo "$geometry" | awk '{print $2}')
        yoffset=$(echo "$geometry" | awk '{print $3}' | cut -d, -f2)
        ssh "$target" "dd if=/dev/fb0 bs=$stride skip=$yoffset count=$height 2>/dev/null" \
            | python3 tools/fb2png.py "$width" "$height" "$stride" "$out"
        echo "Saved $out (${width}x${height})"
        ;;
    run) shift; in_docker "$@" ;;
    ha-image) docker build -t "$HA_IMAGE" ha ;;
    ha-test) shift; in_ha_docker python -m pytest -c ha/pytest.ini ha/tests "$@" ;;
    *) echo "usage: $0 {image|build|check|pak|deploy|log|shot [out.png]|run <cmd>|ha-image|ha-test [pytest args]}" >&2; exit 2 ;;
esac
