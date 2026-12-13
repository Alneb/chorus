// The desktop app's entry; the phone enters through `chorus_app::run` too.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    chorus_app::run();
}
