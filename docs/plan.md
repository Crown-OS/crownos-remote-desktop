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

## Next, in order

1. **Seamless from the guest.** `crownos-remote connect --mode seamless` must call
   `set_unicursor_edge` on the guest's own crownlink once the host is trusted, since that call
   hands this machine's cursor out.
2. **Own workspace on the guest.** crownlink's Linux side already decodes a `Monitor` stream
   into the same viewer window as a mirror, and the host's virtual output and encoder started in
   a live run, but the guest's viewer died with `Wayland connection: Resource temporarily
   unavailable` before the first frame (a non-blocking read on the viewer's Wayland socket in
   `crownlink-viewer`). Fix that in crownlink, then size the virtual output from the request's
   viewport instead of the mirror defaults.
   **Linux as the monitor's display, further.** The receive side of `Monitor` was built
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
