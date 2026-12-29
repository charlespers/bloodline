#!/bin/sh
# Runs a program without this user's session: no notifications, keyring, systemd or windows, and no crash reports.
case $1 in */bloodline) exec "$@" ;; esac  # cargo run
[ "$BLOODLINE_TEST_DESKTOP" ] && exec "$@"
set -- env -u DBUS_SESSION_BUS_ADDRESS -u DISPLAY -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE "$@"
command -v prlimit >/dev/null && set -- prlimit --core=1 "$@"
box="bwrap --dev-bind / / --tmpfs /run/user/$(id -u)"
$box true 2>/dev/null && exec $box "$@"
exec "$@"
