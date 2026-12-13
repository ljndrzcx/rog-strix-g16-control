# Security

## Threat model

- `rogd` runs as root and listens on `/run/rogd.sock` (mode `0660`, group `socket_group`, `wheel` by default).
- Anyone in that group can send the daemon arbitrary bytes. This is the trust boundary: access control is only as fine-grained as the group.
- With socket access, a user can change the profile, charge limit, `asus-armoury` attributes (PPT, TGP, MUX), fan curves, and lighting. There are no shell, file, or network commands.
- The daemon logs one line per request to the journal with uid, pid (from `SO_PEERCRED`), and command.
- It does not defend against root or anyone who edits `/etc/rogd/config.toml` or the saved state: both belong to root.

## What the daemon validates

- Request line: at most 4 KiB, a 2 s receive deadline, valid UTF-8, and a trailing newline. The daemon ignores incomplete lines.
- Strict grammar: an unknown command, misspelled option, or extra argument returns `ERR`.
- `asus-armoury` names: `[A-Za-z0-9_]` only, so `../` cannot escape the directory. The daemon checks each value against the kernel's `min_value`, `max_value`, and `possible_values`.
- Ranges: charge limit 40..=100, brightness 0..=3, colors `RRGGBB`.
- Fan curves: 8 points, 20..=110 °C increasing, 0..=100 %.
- Hardware: the daemon opens only the `hidraw` and `evdev` nodes of known ASUS N-KEY devices.

## Shell actions

`m4_action` and `m5_action` can run a shell command (`sh -c`) as root. Only root's configuration can set them; socket commands cannot. Under the hardened service (`dist/rogd.service`, `nix/module.nix`), those commands run inside the service sandbox: no writes outside `/var/lib/rogd` and `/run`, `$HOME` read-only, and no network sockets.

## systemd hardening

The unit enables `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome=read-only`, `PrivateTmp`, `RestrictAddressFamilies=AF_UNIX AF_NETLINK`, `SystemCallFilter=@system-service`, and `MemoryDenyWriteExecute`. It omits `ProtectKernelTunables`, `PrivateDevices`, and `DevicePolicy=closed` because the daemon writes to `/sys` and `/dev` (`hidraw`, `uinput`, `input`).

## Reporting a vulnerability

Open a private security advisory on GitHub (the repository's *Security* tab > *Report a vulnerability*). Do not publish details in a public issue until a fix is available.
