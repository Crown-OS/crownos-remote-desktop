# Security

## Who is calling

Every connection to `crownos-remoted` arrives on a tailnet address, over WireGuard, from a node
the coordination server admitted. Before reading a byte the daemon asks tailscaled `whois` for
the source address and gets the node's stable id, its MagicDNS name, and the account that owns
it. A source tailscaled does not know is dropped. The listener binds the tailnet addresses only,
never a LAN or wildcard address.

WhoIs is identity, not permission. What the identity is worth is the policy's call.

## Who gets in

`~/.config/crownos/remote_desktop.ron`:

| Key | Default | Meaning |
| --- | --- | --- |
| `enabled` | `false` | Nothing listens until this is true |
| `allow_same_user` | `true` | Nodes signed in with this machine's own tailnet account may ask |
| `allowed_nodes` | `[]` | Stable node ids of other people's machines that may ask |
| `ask_before_joining` | `true` | A card asks the person at the desk before every session |
| `answer_timeout_secs` | `60` | An unanswered card declines the guest |
| `allow_remote_apps` | `false` | Guests may run an installed app here in Window mode |

Anyone else is declined with `NotAllowed` before any media is negotiated. Tailscale ACLs can
additionally close the port to everyone but chosen users.

## Consent

The card names the account and the machine asking and what they ask for. The interim prompt is a
crownotify card; any process of the same user can press its buttons over crownotify's IPC. The
portal-backed prompt that the agent-access work adds to `xdg-desktop-portal-crownos` is the
intended replacement, so that only the compositor's own UI can answer.

## What a guest can do

- Own workspace and window: act within one virtual output, through a seat of the guest's own
  (`crownos_guest_seat_v1`). Its pointer cannot leave the output, its keyboard focus only enters
  windows on it, and it never fires compositor shortcuts. crownpositor offers the global only to
  an unsandboxed client whose executable is named `crownlink-linux`. A name is no proof, but every
  unsandboxed client can already inject into seat-0 through `crownos_input_v1`, which allows more.
- Shared screen: everything the host can do with pointer and keyboard. The host must be told this
  plainly, and the card says so.
- Seamless: the same, entered at an edge, with the host's shortcuts still the host's.
- Window: run one installed app and use it. The guest names the app by its desktop entry id.
  Both sides accept only ids made of `[A-Za-z0-9_-]` parts with dots between them. The host finds
  the entry in the XDG application directories and splits its `Exec` line without a shell. The
  host declines terminal apps and entries that are not applications with `NoSuchApp`. The card
  shows the name of the app. The app runs as the host user and can read the host user's files.
  Thus, if you let a guest run a file manager or a terminal, you give the guest these files.
  This mode is off until you set `allow_remote_apps`.
- Never: unlock a locked session. remoted reads logind's `LockedHint` for the user's graphical
  session, which crownpositor sets while its lock screen is up. A request is declined with
  `Locked` when the screen is locked before the policy runs or after the user answers. A lock
  during a session ends it: the host sends `Leave`, stops the feature and stops a window
  session's app. Guest input counts as activity in crownpositor, on seat-0 and on a guest seat,
  so a guest who works keeps the idle lock away; a view-only guest does not, and the idle lock
  ends a view-only session. A hint that cannot be read counts as locked. Without logind or a graphical
  session, remoted logs a warning and admits guests without this check.

## Transport

Rendezvous and media both travel inside the tailnet. llts additionally seals every datagram with
its own session keys from a Noise handshake, so a media packet is authenticated twice. The media
source must be the host the rendezvous came from: `trust_computer` pins the peer to that address
in crownlink's llts driver, and a datagram or reconnect from another host is dropped before
decryption. The pin lives in memory; after crownlink restarts, a guest that is still trusted is
admitted from anywhere until it is forgotten.

The guest is trusted in crownlink by the llts key it sent, for the session: it is forgotten when
it leaves unless the user had paired it before, and also when remoted stops on SIGTERM. If
remoted is killed, the guest stays trusted until the user forgets it in Settings. While trusted, each side allows the other only the
crownlink feature of the mode: Monitor for own workspace and window, Mirror for shared and
view-only, Unicursor for seamless. The host also grants `RemoteInput` in every mode but view
only. The llts node refuses a request for any other feature, so a guest cannot ask for the
host's camera or files, and the host cannot ask for the guest's screen.
A peer that the user paired before gets its old features back when the session ends; if remoted
stops before that, the peer keeps only the session's feature until the user changes it in
Settings. A view-only guest that stops the mirror and asks for one with input is refused: a
mirror that takes input needs `RemoteInput`, and crownlink drops input from a peer without it.
Locking, volume and media keys need `DeviceControl`, which no guest gets. Any local process can call `trust_computer` on crownlink's socket, as it can call
every other crownlink method: the socket is the user's.

## Private data

Status and WhoIs documents carry login names, device names and the tailnet domain. Login and
display names stay in the process and are shown only to the local user; node names are logged at
`info` when a guest asks to join, since the host's own log is the host's. Test fixtures are
invented.
