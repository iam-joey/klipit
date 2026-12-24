//! Which program looks at pictures for the faces and the person cut-out: Apple's Vision on a Mac, the open networks run in Rust (ONNX, see
//! [`crate::matte::onnx`] and the YuNet face finder in [`crate::layouts::faces`]) everywhere else.
//!
//! `CLIPKIT_VISION` chooses: `vision` (the Mac's own; on a system without it, the networks are used), `onnx` (the networks, also on a Mac: for trying the path
//! a Linux server takes), or `auto` / unset (Vision on a Mac, the networks elsewhere).

/// What looks at pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Apple's Vision framework (macOS only).
    Vision,
    /// Small open networks run with tract.
    Onnx,
}

/// The backend for a request (`CLIPKIT_VISION`) on a system that has Apple's Vision or not.
pub fn resolve(requested: Option<&str>, has_vision: bool) -> Backend {
    match requested
        .map(|name| name.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("onnx") => Backend::Onnx,
        _ if has_vision => Backend::Vision,
        _ => Backend::Onnx,
    }
}

/// The backend in use now.
pub fn backend() -> Backend {
    resolve(
        std::env::var("CLIPKIT_VISION").ok().as_deref(),
        cfg!(target_os = "macos"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_uses_vision_unless_the_networks_are_asked_for() {
        assert_eq!(resolve(None, true), Backend::Vision);
        assert_eq!(resolve(Some(""), true), Backend::Vision);
        assert_eq!(resolve(Some("auto"), true), Backend::Vision);
        assert_eq!(resolve(Some("vision"), true), Backend::Vision);
        assert_eq!(resolve(Some("ONNX"), true), Backend::Onnx);
        assert_eq!(resolve(Some(" onnx "), true), Backend::Onnx);
    }

    #[test]
    fn everywhere_else_uses_the_networks_whatever_is_asked_for() {
        for request in [
            None,
            Some("auto"),
            Some("vision"),
            Some("onnx"),
            Some("nonsense"),
        ] {
            assert_eq!(resolve(request, false), Backend::Onnx);
        }
    }
}
