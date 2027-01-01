//! Fast isolated compilation of the actual native module and trust implementation.
//! The feature name is declared above only for check-cfg; the actual QA example
//! is built through the application crate on Windows, never through this harness.
#![allow(dead_code)]
mod tools;
#[path = "../../../../src-tauri/src/components/folder_v3/mod.rs"]
mod folder_v3;
