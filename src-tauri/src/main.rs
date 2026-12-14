#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let native_messaging = std::env::args_os().skip(1).any(|argument| {
        let Some(argument) = argument.to_str() else {
            return false;
        };
        argument == "--native-messaging-host"
            || argument.starts_with("chrome-extension://")
            || argument.starts_with("extension://")
            || argument.starts_with("moz-extension://")
    });
    if native_messaging {
        clear_download_manager_lib::run_native_messaging_host();
        return;
    }
    clear_download_manager_lib::run();
}
