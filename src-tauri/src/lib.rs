pub mod error;
pub mod clipboard;
pub mod types;
pub mod bounded_set;
pub mod config;
pub mod crypto;
pub mod sync;
pub mod backend;
pub mod commands;
pub mod tray;
pub mod sse_task;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
