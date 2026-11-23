# Plan

## Done

- `crownos-tailnet`: status and WhoIs over tailscaled's socket, tested against a stand-in.
- `crownos-remote-rendezvous`: the control protocol, framed sync and tokio, round-trip tested.
- `crownos-remoted`: tailnet-only listener, WhoIs attribution, policy, crownotify consent card,
  crownlink mirror or monitor start and stop, live `remote_desktop.ron` section. Verified over a
  real tailnet address: attribution, policy, the card's timeout, every decline path. The Allow
  button and every media path are not yet exercised.
- `crownos-remote`: `peers` with a service probe, `connect` through the whole rendezvous,
  `whoami`.

- Trust by key: crownlink's `trust_computer(key, name, address)` and `local_identity()`
  (backed by `AppCommand::Trust` in llts-node and `Driver::introduce` in llts-transport). The
  rendezvous carries each side's llts id and port; on `Accepted` the guest trusts the host and
  says `Ready`, then the host trusts the guest, waits for the llts session and starts the
  feature. Both forget the other when the session ends. Verified with two crownlink daemons on
  this machine over the tailnet address: a view-only session decoded and presented the host's
  screen in the guest's viewer window.
- Capture ring: a GPU layout with auxiliary planes (compressed AMD modifiers) is skipped for
  the next one the compositor offers, which is what made the encoder start here.

- Seamless from the guest: after trust and the llts session, `crownos-remote connect --mode
  seamless` calls `set_unicursor_edge` on its own crownlink, at the edge opposite to the edge
  where the pointer enters the host. When the guest leaves, it stops the feature. Not tested: on
  one machine, the guest's capture and the host's injector are in the same session.
- Own workspace: the viewer and crownlink's Wayland worker read `WouldBlock` as a broken
  connection. Now they read it as "no data". The frame clock of the virtual output stopped after
  the first frame; now crownlink requests a frame for each interval while no frame is in the
  encoder. Tested with two crownlink daemons here: the output has the guest's size and scale
  (1280x800 at 1.25 gives a logical output of 1024x640), and the viewer shows live frames.
- Resize: crownlink `set_monitor_mode` (kept for each peer, applied when the monitor starts, or
  immediately when it runs) and the `ViewerResized` event. `crownos-remote` sends the stable size
  as `Resize`. Tested on a nested crownpositor: a maximized viewer changed the host output from
  900x600 to 3816x2104, and frames continued.
- Window mode (protocol version 2): `--mode window --app <desktop id>`, `allow_remote_apps`, the
  `WORKSPACE=output:NAME` launch target, the `crownos_virtual_output` title event, crownlink
  `set_viewer_title` and `MonitorTitleChanged`, the rendezvous `Title` message, and a server-side
  frame for the viewer. Tested with the host on a nested crownpositor: the floating viewer showed
  `arch clock` in its titlebar with a live picture, the title changed from `arch first title` to
  `arch second title`, and the session ended when the app's window closed. A second request from
  the same guest got `Busy`, an unknown app got `NoSuchApp`, and with `allow_remote_apps` off the
  host declined the mode. On SIGTERM, remoted stops the apps it started.
- Packaging: `crownos-remoted.service` user unit in crownos-iso `packaging/crownos-base`,
  installed, not enabled.
- Narrow features per mode: after trust, each side allows the other only the crownlink feature
  of the mode (Monitor, Mirror or Unicursor). At the end, a peer that this session introduced is
  forgotten, and a peer that the user paired before gets its old features back. crownlink's
  `set_feature` now sends one change to its runtime, not the full cached set, because a stale
  set turned features on again. `trust_computer` now lists the device immediately. Tested on a
  nested crownpositor: during a window session, both daemons stored only Monitor for the peer.
  Not tested: the restore for a peer that was paired before.
- Session lock: remoted follows logind's `LockedHint` for the user's graphical session. It
  declines with `Locked` before the policy and after the answer, and a lock ends a running
  session. Tested by setting the hint with `SetLockedHint` on the live session and back: a
  request while locked got `Locked`, and a lock mid-session ended a window session and stopped
  its app. Not tested: crownpositor's own lock screen.
- Guest seat: `crownos_guest_seat_v1` in crownos-protocols, served by crownpositor (agent cursors
  and guest seats share `state/driven_seat.rs`) and used by crownlink for Monitor input, with
  seat-0 as the fallback. Tested on a nested crownpositor: an own-workspace session created the
  seat `guest-1` for the guest `arch` on its virtual output, and the session end removed it. Not
  tested live: clicks and keys through the seat, since the nested viewer got no real input.
- Shutdown: on SIGTERM or Ctrl-C, remoted ends each session as a lock does (Leave, stop the
  feature and the app, forget or restore the guest), and waits up to 5 s. Tested with a window
  session: the app stopped and the guest was forgotten in the host's crownlink.
- Guest limits: llts has two grants, `RemoteInput` and `DeviceControl`, that only the user's
  choice decides. A mirror that takes input needs `RemoteInput`, and crownlink drops input from
  a peer without it; lock, volume, media keys and the media and volume documents need
  `DeviceControl`. The host grants a guest `RemoteInput` in every mode but view only. Old
  feature stores (`features.pc`, Android `peer_features.bin`) move to a v2 file that gives every
  device both grants. `trust_computer` pins the guest to its rendezvous host. Tested on a nested
  crownpositor: a view-only guest that stopped the mirror and asked for one with input was
  refused by the host's llts node and no pipeline started; shared screen granted Mirror and
  RemoteInput; with the pin, own workspace and view only connected and started both pipelines.
  Not tested: frames reaching the viewer (the nested window was hidden), and crownlink's drop of
  input from a peer without `RemoteInput`, since the refusal came first at the node.

## Next, in order

1. **Release and pin.** Tag a release so the package workflow publishes it, then pin it in
   crownos-iso `components.toml` with the asset's sha256. `tailscale` stays optional: the shared
   package workflow has no `optdepends`.
2. **Two machines.** Every run so far was on one machine. Run shared screen with input (not
   exercised yet), seamless, and window mode between two CrownOS machines, one of them across a
   DERP relay.
3. **Participant seat, the rest:** a named cursor for a guest on shared screen, drawn on the
   host's output; mark the guest workspace as a card in SpaceControl.
4. **Consent through the portal** instead of a crownotify card.
5. **Tailnet-aware bitrate.** Read the route per peer; start relayed sessions lower; show the
   route in the bar indicator. Bench llts at 50 to 150 ms RTT with jitter and tune the
   retransmit horizon.
6. **Settings and bar.** A Remote Desktop pane in crownos-settings for the section above and the
   list of guests; a crownbar indicator with revoke per guest; the Settings toggle enables the
   user unit.
7. **Audio and clipboard** over the existing llts streams; file drop through ffsp.

## Not planned

- Relaying through anything but Tailscale, or an own NAT traversal.
- Non-CrownOS guests. The protocol is open, but the viewer depends on crownlink's media stack.
