// The part of Avahi's D-Bus API that publishes a service (see the
// `*.introspect` files in avahi-daemon).

pub const IF_UNSPEC: i32 = -1;
pub const PROTO_UNSPEC: i32 = -1;

// `AvahiServerState`
pub const SERVER_RUNNING: i32 = 2;

// `AvahiEntryGroupState`
pub const GROUP_ESTABLISHED: i32 = 2;
pub const GROUP_COLLISION: i32 = 3;
pub const GROUP_FAILURE: i32 = 4;

// `AddService` fails with it when another client of the same Avahi has the
// name; a collision with another host comes as `GROUP_COLLISION` instead.
pub const COLLISION_ERROR: &str = "org.freedesktop.Avahi.CollisionError";

// One module per interface: both have a `StateChanged` signal, and the macro
// names its types after it.
pub mod server {
    use zbus::proxy;

    use crate::discovery::avahi::entry_group::EntryGroupProxy;

    #[proxy(
        interface = "org.freedesktop.Avahi.Server",
        default_service = "org.freedesktop.Avahi",
        default_path = "/"
    )]
    pub trait Server {
        fn get_state(&self) -> zbus::Result<i32>;

        #[zbus(object = "EntryGroup")]
        fn entry_group_new(&self);

        fn get_alternative_service_name(&self, name: &str) -> zbus::Result<String>;

        #[zbus(signal)]
        fn state_changed(&self, state: i32, error: &str) -> zbus::Result<()>;
    }
}

pub mod entry_group {
    use zbus::proxy;

    #[proxy(
        interface = "org.freedesktop.Avahi.EntryGroup",
        default_service = "org.freedesktop.Avahi"
    )]
    pub trait EntryGroup {
        #[expect(clippy::too_many_arguments, reason = "Avahi's `AddService` signature")]
        fn add_service(
            &self,
            interface: i32,
            protocol: i32,
            flags: u32,
            name: &str,
            kind: &str,
            domain: &str,
            host: &str,
            port: u16,
            txt: &[Vec<u8>],
        ) -> zbus::Result<()>;

        fn commit(&self) -> zbus::Result<()>;

        fn reset(&self) -> zbus::Result<()>;

        #[zbus(signal)]
        fn state_changed(&self, state: i32, error: &str) -> zbus::Result<()>;
    }
}
