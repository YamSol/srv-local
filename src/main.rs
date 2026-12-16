// Sem console: o app vive na bandeja do Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    println!("srv-local {}", srv_local::VERSION);
}
