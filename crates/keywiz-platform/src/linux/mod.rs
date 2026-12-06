//! Linux backend: `keywiz-inputd` client, GNOME layout switching, xkbcommon tables.

pub mod gnome;
pub mod inputd_client;
pub mod xkb;

pub use gnome::GnomeLayoutSwitcher;
pub use inputd_client::InputdClient;
pub use xkb::XkbLayoutTables;
