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

## Next, in order

1. **crownlink-linux: trust by key and address.** Add IPC `trust_computer(key, name, address)`
   and `untrust(id)`, which `upsert` a `TrustedPeer` of class Computer and dial the address as a
   static peer (the `static_peers` path exists, today fed by `CROWNLINK_STATIC_PEERS`). Both
   sides of a rendezvous call it with the other's `Hello.device_key` and tailnet address once the
   host accepted, which gives the IK reconnect handshake its keys. Expose crownlink's own llts
   identity over IPC so `Hello.device_key` is real. With this, a session starts with no prior
   pairing.
2. **crownlink-linux: Linux as the monitor's display, and seamless from the guest.** `crownos-remote connect --mode seamless` must call `set_unicursor_edge` on the guest's own crownlink once the host is trusted, since that call hands this machine's cursor out.
   **Linux as the monitor's display.** The receive side of `Monitor` was built
   for tablets; the Linux viewer and input forwarding exist for `Mirror`. Add the role so a
   CrownOS guest shows the host's virtual output in a window (fullscreen or its own workspace)
   and forwards input, and have `crownos-remote connect` open it.
3. **Resize.** Forward `Resize` to a `set_mode` on the virtual output so the workspace follows
   the guest's window.
4. **Participant seat** (shared with the agent cursor, crownpositor issue #10): one seat per
   guest, Figma-style cursor with the account's display name, focus confined to the guest's
   workspace. Mark the guest workspace as a card in SpaceControl.
5. **Consent through the portal** instead of a crownotify card; session-lock handling
   (decline with `Locked`, end on lock).
6. **Tailnet-aware bitrate.** Read the route per peer; start relayed sessions lower; show the
   route in the bar indicator. Bench llts at 50 to 150 ms RTT with jitter and tune the
   retransmit horizon.
7. **Settings and bar.** A Remote Desktop pane in crownos-settings for the section above and the
   list of guests; a crownbar indicator with revoke per guest.
8. **Packaging.** `crownos-remoted.service` user unit in crownos-iso `packaging/`, enabled by the
   Settings toggle; `tailscale` as an optional dependency; pin the component in
   `components.toml`.
9. **Audio and clipboard** over the existing llts streams; file drop through ffsp.

## Not planned

- Relaying through anything but Tailscale, or an own NAT traversal.
- Non-CrownOS guests. The protocol is open, but the viewer depends on crownlink's media stack.
