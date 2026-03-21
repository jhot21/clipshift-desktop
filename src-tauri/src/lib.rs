pub mod error;
pub mod clipboard;
pub mod types;
pub mod bounded_set;
pub mod config;
pub mod crypto;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
