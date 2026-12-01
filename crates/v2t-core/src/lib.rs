//! Shared logic for V2Tunnel: share-link parsing, sing-box config generation
//! and the IPC protocol spoken between the GUI and the privileged daemon.

pub mod config;
pub mod error;
pub mod ipc;
pub mod links;
pub mod profile;
pub mod settings;

pub use config::{build_config, build_test_config, BuildOptions, TUN_INTERFACE};
pub use error::{Error, Result};
pub use links::{parse_link, parse_subscription, reuse_profile_ids};
pub use profile::{Profile, Protocol, Tls, Transport};
pub use settings::{Settings, UpstreamProxy};
