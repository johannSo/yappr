#!/bin/sh
# Starts the container image as README.md says and checks that it serves, that
# it stops, and that a new container knows what the old one knew. Removes
# everything it made. DOCKER=podman uses Podman.
#
#   scripts/try-image.sh <image> <version>
set -eu
image="$1"
version="$2"
docker="${DOCKER:-docker}"
name="yappr-try-$$"
address=192.0.2.7
files=/data/.local/share/yappr/identity
work="$(mktemp -d)"

fail() {
    echo "try-image.sh: $1" >&2
    "$docker" logs "$name" >&2 || true
    exit 1
}

clean() {
    "$docker" rm -f "$name" >/dev/null 2>&1 || true
    "$docker" volume rm "$name" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap clean EXIT

start() {
    # Not the default of Podman without root, which has the computer's address.
    "$docker" run -d --name "$name" --network bridge --hostname server -v "$name:/data" \
        --read-only --cap-drop ALL --security-opt no-new-privileges "$@" "$image" >/dev/null
    for _ in $(seq 60); do
        ! "$docker" exec "$name" yappr status --shared >/dev/null 2>&1 || return 0
        [ "$("$docker" inspect -f '{{.State.Running}}' "$name")" = true ] || break
        sleep 0.5
    done
    fail "it doesn't get ready"
}

stop() {
    before="$(date +%s)"
    "$docker" stop -t 10 "$name" >/dev/null
    took="$(($(date +%s) - before))"
    [ "$took" -lt 5 ] || fail "it took $took s to stop"
    code="$("$docker" inspect -f '{{.State.ExitCode}}' "$name")"
    [ "$code" = 0 ] || fail "it ended with $code"
    ! "$docker" logs "$name" 2>&1 | grep -q yappr:// || fail "a pairing code is in the log"
}

identity() {
    rm -rf "$work/identity"
    "$docker" cp "$name:$files" "$work/identity" >/dev/null || return 1
    cat "$work"/identity/* | sha256sum
}

said="$("$docker" run --rm "$image" --version)"
[ "$said" = "yappr $version" ] || fail "it says \"$said\""
case "$("$docker" image inspect -f '{{.Config.User}}' "$image")" in
"" | 0* | root*) fail "it runs as root" ;;
esac

# Nobody told it how others get in, so a code would lead nowhere.
start
said="$("$docker" exec "$name" yappr pair 2>&1)" && fail "a code without an address: $said"
case "$said" in *YAPPR_ADDRESS*) ;; *) fail "it says \"$said\"" ;; esac
first="$(identity)"
stop
"$docker" rm "$name" >/dev/null

start -e "YAPPR_ADDRESS=$address:8000" -p 127.0.0.1::7411
case "$("$docker" exec "$name" yappr pair)" in
"yappr://$address:8000/"*) ;;
*) fail "the code has another address" ;;
esac
[ "$(identity)" = "$first" ] || fail "it is another computer now"
stop
echo "$image works"
