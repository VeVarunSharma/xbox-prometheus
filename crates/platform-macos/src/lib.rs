#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
pub use macos::MacOutputSink;

#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
pub struct MacOutputSink;
