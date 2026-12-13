# Sourced only inside the isolated Xvfb and D-Bus test session.
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; if [[ -n ${fpid:-} ]]; then fcitx5-remote -e || true; wait "$fpid" || true; fi; rm -rf -- "$scratch"' EXIT
export HOME="$scratch/home" XDG_RUNTIME_DIR="$scratch/runtime" XDG_DATA_HOME="$scratch/data" XDG_CACHE_HOME="$scratch/cache"
mkdir -p "$HOME" "$XDG_CONFIG_HOME/fcitx5" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
cat >"$XDG_CONFIG_HOME/fcitx5/profile" <<'PROFILE'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=anthy

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=anthy
Layout=

[GroupOrder]
0=Default
PROFILE
export XMODIFIERS=@im=fcitx LC_ALL=C.UTF-8
fcitx5 --disable=wayland,waylandim,spell,notifications,notificationitem,clipboard,ibusfrontend,kimpanel >"$scratch/ime.log" 2>&1 &
fpid=$!
for attempt in {1..50}; do
    if fcitx5-remote -q >/dev/null 2>&1; then break; fi
    sleep 0.1
done
kill -0 "$fpid" || { cat "$scratch/ime.log"; exit 1; }
launch() {
    "$binary" --open "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
