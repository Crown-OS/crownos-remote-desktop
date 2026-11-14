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
    // Window mode starts a program here, so it is off unless turned on.
    allow_remote_apps: false,
)
```

and run `crownos-remoted` (a user service once packaged). On the guest:

```sh
crownos-remote peers                       # who is online, and who is sharing
crownos-remote connect desk                # a workspace of your own on "desk"
crownos-remote connect desk --mode shared  # desk's screen, with control
crownos-remote connect desk --mode seamless --edge left
crownos-remote connect desk --mode window --app org.gnome.Nautilus  # one app, as a window
```

The title of a window-mode window is the host's name and the app's title, for example
`desk Downloads`. Thus, in floating mode, you can identify windows of the same app from different
machines. One guest can have one session on a host at a time.

The host sees a card naming the account and machine that asks, with Allow and Decline.

## Status

Tested on one machine, with two crownlink daemons on its tailnet address: view only, own
workspace in the guest's size and scale, resize when the guest's window changes size, and window
mode. In window mode the title follows the app, the floating window shows `{host} {title}` in its
titlebar, and the session ends when the app's window closes. Window mode needs the crownpositor
and crownlink changes of protocol version 2. Not tested: shared screen with input, seamless (on
one machine, seamless gives the session's own pointer to itself), and sessions between two
machines. [docs/plan.md](docs/plan.md) lists what is next;
[docs/architecture.md](docs/architecture.md) explains how the pieces fit and why it is cheap on
the wire and the GPU; [docs/security.md](docs/security.md) says who gets in and what they can do.

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Sibling CrownOS repositories are path dependencies one directory up, as everywhere in CrownOS.
