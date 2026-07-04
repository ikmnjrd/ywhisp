//! Rust-side constants and domain names for the protocol defined in
//! `docs/protocol.md`.

/// Current protocol version defined in `docs/protocol.md`.
pub const PROTOCOL_VERSION: u8 = 1;

/// Magic byte used by ywhisp binary WebSocket frames.
pub const BINARY_MAGIC: u8 = b'v';

/// Binary frame version used by the initial WebSocket transport mapping.
pub const BINARY_FRAME_VERSION: u8 = 1;

/// Binary frame kind values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BinaryFrameKind {
    PointerDelta = 0x01,
    AudioPcm16 = 0x02,
}

impl BinaryFrameKind {
    #[must_use]
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0x01 => Some(Self::PointerDelta),
            0x02 => Some(Self::AudioPcm16),
            _ => None,
        }
    }
}

/// Dictation mode names shared by the daemon and client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationMode {
    Draft,
    Immediate,
    Command,
}

impl DictationMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Immediate => "immediate",
            Self::Command => "command",
        }
    }
}

/// Segment lifecycle states defined by the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentState {
    Draft,
    Inserted,
    Deleted,
    Committed,
}

impl SegmentState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Inserted => "inserted",
            Self::Deleted => "deleted",
            Self::Committed => "committed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_frame_kinds_are_stable() {
        assert_eq!(
            BinaryFrameKind::from_u8(0x01),
            Some(BinaryFrameKind::PointerDelta)
        );
        assert_eq!(
            BinaryFrameKind::from_u8(0x02),
            Some(BinaryFrameKind::AudioPcm16)
        );
        assert_eq!(BinaryFrameKind::from_u8(0xff), None);
    }

    #[test]
    fn dictation_mode_names_match_protocol() {
        assert_eq!(DictationMode::Draft.as_str(), "draft");
        assert_eq!(DictationMode::Immediate.as_str(), "immediate");
        assert_eq!(DictationMode::Command.as_str(), "command");
    }

    #[test]
    fn segment_state_names_match_protocol() {
        assert_eq!(SegmentState::Draft.as_str(), "draft");
        assert_eq!(SegmentState::Inserted.as_str(), "inserted");
        assert_eq!(SegmentState::Deleted.as_str(), "deleted");
        assert_eq!(SegmentState::Committed.as_str(), "committed");
    }
}
