//! # Faces Module
//!
//! The files of the type everything is set in, all variable but for the
//! mathematics. They are SIL OFL 1.1, bundled with their licences in
//! `fonts/`.

/* CONSTANTS */

/// Inter, the type of the interface.
pub const INTER: &[u8] = include_bytes!("../fonts/InterVariable.ttf");
/// Literata, the type for reading.
pub const LITERATA: &[u8] = include_bytes!("../fonts/Literata.ttf");
/// Literata's italic.
pub const ITALIC: &[u8] = include_bytes!("../fonts/Literata-Italic.ttf");
/// JetBrains Mono, the type of code.
pub const MONO: &[u8] = include_bytes!("../fonts/JetBrainsMono.ttf");
/// Noto Sans Math, for the characters the others lack.
pub const MATH: &[u8] = include_bytes!("../fonts/NotoSansMath-Regular.ttf");
