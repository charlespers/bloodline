Run from the repo on Ubuntu x86_64 with KVM and Chrome installed (packages in build).
Use a new private path with 10 GB free. The first build downloads Arch packages
and the tagged Omarchy tree. It reads the kernel with sudo. Only the guest uses
the test account. The VM has no network card, no host display and no sign-ins.
Only its share/ directory is passed through. There is no systemd session:
seatd, a private D-Bus, Hyprland and Quickshell start directly. The stock
Omarchy Lua loads, but not every app or boot service is installed.

    cargo build
    d=$HOME/wayl-vm
    tests/desktop/build "$d"
    tests/desktop/vm "$d"   # leave running; Ctrl-C discards the guest
    # In a second terminal after READY appears in $d/boot:
    tests/desktop/send "$d" 'hyprctl monitors; bloodline setup --yes'
    echo "sendkey meta_l-b" | socat - UNIX-CONNECT:"$d/monitor"
    tests/desktop/send "$d" 'hyprctl clients; grim /mnt/desktop.png'

send runs one shell line in the guest. Keep lines below 4096 bytes; for
longer scripts put a file under share/ and run it from /mnt in the guest.

For the interrupt, reinstall and byte comparison, before installing:

    cp tests/desktop/smoke "$d/share/"
    tests/desktop/send "$d" 'bash /mnt/smoke && echo passed'

The guest user is test (throwaway password desk). To exercise the lock use
`omarchy-shell lock lock`; check `bloodline ws desk.state` before unlocking
with the monitor's sendkey. Use `omarchy-shell notifications act` then
sendkey 2 on the setup question for No. Never run these on the host.

For a restore with distinct XDG state and config paths, copy backup into
share/ and run `bash /mnt/backup` with send. Stop QEMU, start vm again
(the root disk is fresh and the machine id changes) and run
`bash /mnt/backup restore`. Only the archive crosses in share/. External
vaults are references; their source folders must travel separately.

For the local server and crash checks, install, open the panel and copy
proof and restart into share/. Run these with send:

    bash /mnt/proof
    bloodline ws desk.test
    python /mnt/restart chrome-extension
    python /mnt/restart daemon
    python /mnt/restart bar
    bloodline ws ask.list

The test measures process replacement, not first paint. The shell can cache
a plugin until it restarts. To test changed QML, use a fresh VM or restart
Quickshell with the command in session.

For Chrome shortcuts, copy commands into share/ and run
`timeout 30 python /mnt/commands` twice after setup. Each run starts a
new profile under the policy and reads only this extension's bindings
from Chrome's shortcuts page. No key is assigned by the test. On Chrome
159, Ctrl+E was displayed but inactive, and Ctrl+K unbound. Both went to
search. Alt+B and Alt+K were active in two clean profiles. Try
`sendkey alt-b` then `sendkey alt-k` from the monitor. The panel reads
chrome.commands.getAll in its own profile, including after a manual change.

For screen sharing, copy share into the guest exchange directory, then run
`bash /mnt/share` with send. Use this only in the offline VM. It installs
a stand-in for Omarchy's separate preview picker, which always returns
the one virtual output. The browser prompt, PipeWire and Hyprland portal
are real. In Chrome click Share, Entire screen, the thumbnail, then Share.
Check the title is Sharing, `pw-dump | grep xdph` names a stream and
`bloodline ws desk.state` says sharing. Restart the daemon and check again.
Close the tab and check quiet ends.

The monitor accepts `screendump /tmp/wayl.ppm` to see the guest. For a
click use send to run `hyprctl dispatch 'hl.dsp.cursor.move({x=50,y=278})'`,
then send `mouse_button 1` and `mouse_button 0` to the monitor. For a box,
move between the two button commands. A black screen may mean the guest
locked itself: send Shift to wake it, then the test password and Return.
