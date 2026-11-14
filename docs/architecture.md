# Architecture

## What already exists

Almost every hard part of a remote desktop between two CrownOS machines was built for the phone
and tablet link, and is reused unchanged:

| Need | Where it lives | Notes |
| --- | --- | --- |
| Capture a workspace or output on the GPU | crownpositor, `crownos_screencast_v1` | dmabuf ring, rendered only on damage, per-frame damage rects, cursor as metadata, `max_fps`, explicit sync |
| A workspace nobody at the host sees | crownpositor, `crownos_virtual_output_v1` | "a headless remote desktop" is in its description; frame clock driven by the consumer's `request_frame` |
| Inject a guest's input | crownpositor, `crownos_guest_seat_v1` (own workspace, window), `crownos_input_injector_v1` (shared screen, seamless) | a seat of the guest's own confined to their output; seat-0 where the guest works on the host's output |
| Pointer and keyboard crossing an edge | crownpositor, `crownos_input_capture_v1` | the unicursor barrier |
| Encode without copies | crownlink-linux `media::video` | VA-API, dmabuf import per ring slot, HEVC/H.264/AV1, no B-frames, IDR on request, CBR with a one-frame HRD budget, ROI |
| Decode and present without copies | crownlink-linux `media::present`, `crownlink-viewer` | VA-API decode to DRM PRIME, `linux-dmabuf` import, `wp_viewporter`, `wp_presentation` |
| Transport | llts-protocol | encrypted UDP, 1200-byte datagrams, adaptive parity and retransmission, GCC-style congestion control, priority lanes (control > input > audio > data > video), DSCP marking, batched I/O |
| The three sharing modes | crownlink-linux `features::{monitor, mirror, unicursor}` | monitor = own workspace, mirror = shared screen, unicursor = seamless |
| Discovery, pairing, trust | crownlink-linux, llts-node, llts-transport | BLE and mDNS beacons, Noise XX/XXpsk3 pairing, IK reconnect from a trust store |

What is new for a tailnet is the last row. Two CrownOS machines across the internet cannot see
each other's beacons and have no pairing moment, but they do share a tailnet, which already
knows who every node is. So discovery and trust move to Tailscale, and the rest stays.

## Components

```
guest machine                                     host machine
───────────────────────────                       ────────────────────────────────────────
crownos-remote (CLI / app)                        crownos-remoted (user service)
  tailnet: peers, addresses   ── TCP :47480 ──▶     tailnet: WhoIs(source address)
  rendezvous: Hello, Request  ◀── Decision ───      policy → consent card → crownlink IPC
                                                        │ start_monitor / start_mirror /
crownlink (viewer, decoder)   ◀══ llts UDP ═══▶         │ set_unicursor_edge
  input → llts input lane                           crownlink daemon
                                                        virtual output ─ screencast ─ VA-API
                                                        injector (guest seat, see below)
```

`crownos-tailnet` talks to `tailscaled` over `/var/run/tailscale/tailscaled.sock` with two calls:
`status` for the peer list and this machine's addresses, and `whois` for the node and account
behind a source address. Nothing in this repository does cryptography; WireGuard did it.

`crownos-remote-rendezvous` is a postcard protocol in length-prefixed frames over one TCP
connection, kept open for the session's lifetime. Both sides send a `Hello` (version, display
name, llts key, media port, capabilities); the guest sends one `Request` (mode, viewport, edge);
the host answers `Accepted` or `Declined(reason)`. Afterwards only `Resize` and `Leave` travel.

`crownos-remoted` binds the rendezvous port on this machine's tailnet addresses only. For every
connection: WhoIs first, then the greeting, then policy, then the consent card, then the crownlink
feature for the mode. The connection closing ends the session and stops the feature.

## Modes

| Mode | What the guest gets | crownlink feature | Compositor pieces |
| --- | --- | --- | --- |
| Own workspace | A virtual output in the guest's size and scale, with their own cursor and focus. Appears to the host as a workspace card they can look at. | `Monitor` | virtual output, workspace screencast, injector on that output, participant seat |
| Shared screen | The host's output as the host sees it, with the guest's cursor drawn on it. | `Mirror` with remote input | output screencast, injector, participant seat |
| View only | The same picture, no input. | `Mirror` without remote input | output screencast |
| Seamless | No picture. The guest's pointer leaves their screen at an edge and arrives on the host's. | `Unicursor`, armed on the guest (`set_unicursor_edge` hands this machine's cursor out) | input capture on the guest, injector on the host |
| Window | One app of the host's in a window on the guest, titled `{host} {title}`. | `Monitor`, with one app launched onto its output | virtual output, `WORKSPACE=output:NAME` launch target, output title event |

### Window mode

A remote window is an own-workspace session with one app. The host makes a virtual output that
has the size of the guest's window. The host starts the app with
`WORKSPACE=output:VIRTUAL-crownlink-<id>`. crownpositor shows the app maximized on that output,
without a titlebar. The picture uses the same path as the other modes: the screencast gives a
dmabuf to the encoder, and the guest decodes into a dmabuf that its window shows. The app draws
one time, on the host. No process copies the pixels.

```
host crownpositor ── crownos_virtual_output.title ──▶ host crownlink ── MonitorTitleChanged ──▶ crownos-remoted
                                                                                                    │ Title
guest crownpositor ◀── xdg_toplevel.set_title ── crownlink-viewer ◀── set_viewer_title ── crownos-remote
       │ configure                                                                                   ▲
       └──▶ crownlink-viewer ── WindowSize ──▶ guest crownlink ── ViewerResized ──────────────────────┘
                                                                         Resize ──▶ host set_monitor_mode
```

- Title: crownpositor sends the title of the front window on a virtual output to the client that
  owns the output (`crownos_virtual_output_v1` version 2, event `title`). The viewer asks for a
  server-side frame, and the guest shows the title as `{host} {title}`. Thus, in floating mode,
  the user can identify windows of the same app from different machines.
- Frames: the frame clock of a virtual output moves only when crownlink requests a frame. When
  no frame is in the encoder, crownlink requests one frame for each frame interval. An output
  with no change gives no frame, so a window with no change costs one request for each interval.
- Size: the viewer reports each configure of its window. The guest sends the size when the size
  is stable for 300 ms, because each mode change makes the host build a new encoder. A floating
  viewer selects its own size, so the first resize occurs when the user resizes the window.
- End: the session ends when the app's window closes, or when the first process of the app stops
  before it shows a window. The host stops the process group of the app before it removes the
  output. Thus the windows of the app do not move to the host's screen.
- One session for each guest: crownlink makes one monitor output for each peer, and trusts the
  peer for one session. The host declines a second request from the same node with `Busy`.
- An app that has only one instance can send a new window to an instance that already runs on the
  host. That window opens on the host's screen, not on the guest's output, and the session ends.

A guest who works on an output of their own gets a seat of their own through
`crownos_guest_seat_v1`: crownlink creates it for the Monitor stream, named after the guest and
confined to the guest's virtual output. The pointer cannot leave that output, keyboard focus only
enters windows on it, and the host's pointer and focus stay where they are. crownpositor drives
guest seats and agent cursors with the same code (`state/driven_seat.rs`). Nothing is drawn for a
guest seat, because the guest sees their own pointer over the picture. A compositor without the
protocol gets the guest's input on seat-0, as before. Shared screen still injects into seat-0,
since the guest works on the host's own output there.

## Why it is cheap

- No copies between the compositor and the network. The screencast ring hands the encoder a
  dmabuf; the encoder imports it once per slot; the bitstream goes to the socket. The decoder's
  output is a dmabuf the viewer attaches to its surface.
- Nothing is rendered or sent when nothing changes. A virtual output renders only on
  `request_frame`, which the encoder issues when it has a free slot; the screencast reports
  damage, so a still workspace costs nothing but a heartbeat.
- The cursor is metadata, not pixels. Pointer motion does not re-encode a frame; the guest draws
  its own cursor locally with no round trip.
- The transport spends nothing on a clean link. Parity and retransmission are adaptive. llts sizes
  the whole datagram, header and tag included, to 1200 bytes until path probing says more; an IPv6
  packet on Tailscale's 1280-byte interface carries 1232 bytes of UDP payload, so nothing fragments.
- Bitrate follows the path. llts's congestion control already reacts to delay; the tailnet
  snapshot also says whether a peer is reached directly or through a DERP relay, so the host can
  start lower and tell the user when a relay is in the way.

Open items to measure, not assume: llts was tuned for LAN and USB. Its retransmit cache ages out
at 200 ms, which is fine at 20 ms RTT and marginal at 150 ms; the bench sweeps loss but not delay.
Run it with 50 to 150 ms of delay and jitter before trusting the defaults across continents.

## Audio and clipboard

Opus voice and PipeWire capture exist in crownlink (`media::audio`), as does clipboard sync over
llts state. Both are later phases here; neither needs new transport.
