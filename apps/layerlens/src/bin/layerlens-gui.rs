//! The window alone. On Windows this is the one to start from Explorer: it opens no console.

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    std::process::exit(layerlens::main_gui());
}
