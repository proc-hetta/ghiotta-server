// The part of Avahi's D-Bus API that publishes a service (see the
// `*.introspect` files in avahi-daemon).

use num_enum::FromPrimitive;

pub const IF_UNSPEC: i32 = -1;
pub const PROTO_UNSPEC: i32 = -1;

// `AvahiServerState`
#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive)]
#[repr(i32)]
pub enum ServerState {
    Invalid = 0,
    Registering = 1,
    Running = 2,
    Collision = 3,
    Failure = 4,
    #[num_enum(catch_all)]
    Other(i32),
}

// `AvahiEntryGroupState`
#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive)]
#[repr(i32)]
pub enum GroupState {
    Uncommitted = 0,
    Registering = 1,
    Established = 2,
    Collision = 3,
    Failure = 4,
    #[num_enum(catch_all)]
    Other(i32),
}

// `AddService` fails with it when another client of the same Avahi has the
// name; a collision with another host comes as `GroupState::Collision` instead.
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
