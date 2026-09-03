#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "windows")]
pub use windows::WindowsOutputSink;

#[cfg(not(target_os = "windows"))]
#[derive(Debug)]
pub struct WindowsOutputSink;
