// This opt-in, non-release example is available only with the isolated QA
// component trust and a Windows target. No production profile is touched.
#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err(std::io::Error::other(
            "usage: qa-folder-media <QA-signed-catalog-v3.json> <package>",
        ));
    }
    clear_download_manager_lib::qa_probe_folder_media(
        std::path::Path::new(&args[0]),
        std::path::Path::new(&args[1]),
    )
}
#[cfg(not(windows))]
fn main() {
    eprintln!("The actual folder runtime probe requires Windows.");
    std::process::exit(2);
}
