# Architecture

## What already exists

Almost every hard part of a remote desktop between two CrownOS machines was built for the phone
and tablet link, and is reused unchanged:

| Need | Where it lives | Notes |
| --- | --- | --- |
| Capture a workspace or output on the GPU | crownpositor, `crownos_screencast_v1` | dmabuf ring, rendered only on damage, per-frame damage rects, cursor as metadata, `max_fps`, explicit sync |
| A workspace nobody at the host sees | crownpositor, `crownos_virtual_output_v1` | "a headless remote desktop" is in its description; frame clock driven by the consumer's `request_frame` |
| Inject a guest's input | crownpositor, `crownos_input_injector_v1` | pointer, keyboard, touch; absolute motion as fractions of the target output |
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

A guest's own cursor and keyboard focus are the same mechanism the agent cursor needs
(crownpositor issue #10): a second seat with its own pointer, drawn in a colour with a name flag,
confined to the workspace it was given. Until that lands, guest input goes through seat-0 and
shares the host's pointer, which is what crownlink's phone and tablet features do today.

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
