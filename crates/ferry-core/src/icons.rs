/// Semantic icon keys. Mapping to SF Symbols / Fluent icons: design/icon-map.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKey {
    Host,
    HostEc2,
    HostSsh,
    HostManual,
    Terminal,
    Files,
    Tunnel,
    TunnelUp,
    TunnelDown,
    Favorite,
    Group,
    Recent,
    Refresh,
    Settings,
    Warning,
    Error,
    Power,
    Copy,
    Console,
    Key,
}
