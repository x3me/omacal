#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Before anything else touches a clock: the display-zone setting works
    // by exporting TZ, and everything downstream captures the zone at
    // process start. See `apply_display_tz_early`'s own comment.
    omacal_lib::apply_display_tz_early();
    // Straight after it, while `TZ` is what this process will live with: the
    // name the UI labels every hour with and stamps on the events it writes.
    omacal_lib::freeze_effective_timezone();
    omacal_lib::run();
}
