//! Isolated offline profile and local-only resource preparation support for this unofficial fork.

pub mod profile;
pub mod source;

pub use profile::{
    add_profile, add_profile_in, has_offline_account, is_account_offline, is_offline_uuid,
    is_offline_uuid_in, offline_status, offline_uuid, offline_uuids, remove_offline_record,
    validate_username,
};
pub use source::{
    auto_detect_sources, build_local_preparer_command, classify_local_source,
    collect_local_java_homes, detect_prism_root, find_local_java, has_minecraft_version,
    java_major_for, minecraft_version_for, LocalSource, LocalSourceKind,
};

/// Disables official Horizon telemetry and heartbeat pings by default unless explicitly configured.
pub fn init_fork_defaults() {
    // SAFETY: called once at process startup before worker threads are spawned.
    unsafe {
        if std::env::var_os("HORIZON_TELEMETRY_URL").is_none() {
            std::env::set_var("HORIZON_TELEMETRY_URL", "off");
        }
        if std::env::var_os("HORIZON_NO_HEARTBEAT").is_none() {
            std::env::set_var("HORIZON_NO_HEARTBEAT", "1");
        }
    }
}
