//! `~/.config/crownos/remote_desktop.ron`, live like every CrownOS section.

use crownos_remote_rendezvous::DEFAULT_PORT;

crownos_config::section! {
    /// Who may join this desktop over the tailnet, and how they are let in.
    pub struct RemoteDesktop in "remote_desktop", keys RemoteDesktopKeys {
        /// Whether this machine accepts guests at all.
        pub enabled as Enabled: bool = false,
        /// The TCP port guests knock on, on this machine's tailnet addresses only.
        pub port as Port: u16 = DEFAULT_PORT,
        /// Nodes signed in with the same tailnet account as this machine may join.
        pub allow_same_user as AllowSameUser: bool = true,
        /// Stable node ids of other people's machines that may join.
        pub allowed_nodes as AllowedNodes: Vec<String> = Vec::new(),
        /// Ask on screen before every session, even from an allowed node.
        pub ask_before_joining as AskBeforeJoining: bool = true,
        /// How long a prompt waits for an answer before the guest is turned away.
        pub answer_timeout_secs as AnswerTimeoutSecs: u32 = 60,
        /// Guests may run an installed app here and see it as a window of their own. Off by
        /// default: it starts a program, which is more than showing a screen.
        pub allow_remote_apps as AllowRemoteApps: bool = false,
    }
}
