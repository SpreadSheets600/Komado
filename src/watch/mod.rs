#[cfg(not(target_os = "android"))]
pub mod glimpse;
#[cfg(not(target_os = "android"))]
pub mod mpv;
#[cfg(not(target_os = "android"))]
pub mod playing;
pub mod subtitles;
pub mod video;
