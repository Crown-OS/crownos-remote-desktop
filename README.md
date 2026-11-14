# crownos-remote-desktop

Share a CrownOS desktop with another CrownOS machine over your tailnet. The guest gets a
workspace of their own on the host, with their own cursor and keyboard focus, so the host keeps
working on theirs; or the host's screen itself, with or without control; or no picture at all,
just their pointer and keyboard crossing onto the host's desktop at an edge.

Tailscale does identity, reachability and encryption. crownlink does capture, encoding, transport
and the guest's virtual output. This repository is what sits between: finding peers, saying who
is calling, asking the person at the desk, and starting the right crownlink feature.

| Crate | Binary | What it is |
| --- | --- | --- |
| `crates/tailnet` → `crownos-tailnet` | | tailscaled's local API: peers, addresses, WhoIs |
| `crates/rendezvous` → `crownos-remote-rendezvous` | | the control conversation: Hello, Request, Decision, Resize, Leave |
| `crates/remoted` | `crownos-remoted` | the host: listens on tailnet addresses, attributes, judges, asks, starts crownlink |
| `crates/remote` | `crownos-remote` | the guest from a terminal: `peers`, `connect`, `whoami` |

## Use

On the host, turn sharing on in `~/.config/crownos/remote_desktop.ron`:

```ron
(
    enabled: true,
    // Nodes signed in as you may ask to join; others only if listed here by stable node id.
    allow_same_user: true,
    allowed_nodes: [],
    ask_before_joining: true,
)
```

and run `crownos-remoted` (a user service once packaged). On the guest:

```sh
crownos-remote peers                       # who is online, and who is sharing
crownos-remote connect desk                # a workspace of your own on "desk"
crownos-remote connect desk --mode shared  # desk's screen, with control
crownos-remote connect desk --mode seamless --edge left
```

The host sees a card naming the account and machine that asks, with Allow and Decline.

## Status

A view-only session works end to end between two crownlink daemons on one tailnet: the guest is
attributed by tailscaled, judged by the policy, asked about on the host's screen; the two
crownlinks trust each other by key through the rendezvous, connect over llts, and the host's
screen is decoded and presented in a viewer window on the guest with no copies. Shared screen
uses the same pipeline with input forwarded, which has not been exercised yet; own workspace and
seamless mode wait on the items in [docs/plan.md](docs/plan.md). [docs/architecture.md](docs/architecture.md)
explains how the pieces fit and why it is cheap on the wire and the GPU;
[docs/security.md](docs/security.md) says who gets in and what they can do.

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Sibling CrownOS repositories are path dependencies one directory up, as everywhere in CrownOS.
