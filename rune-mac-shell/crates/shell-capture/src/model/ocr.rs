use std::fmt;

use serde::{Deserialize, Serialize};

/// Single recognized word with pixel bounding box relative to the input image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Single recognized text line and its constituent words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub words: Vec<OcrWord>,
}

/// Complete OCR output for a captured image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrResult {
    pub language_tag: String,
    pub full_text: String,
    pub lines: Vec<OcrLine>,
}

/// Metadata describing an installed Windows OCR recognizer language pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcrLanguageInfo {
    pub tag: String,
    pub display_name: String,
}

/// Structured OCR failure allowing UI to guide users to install a Windows OCR language pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcrError {
    NoLanguageAvailable,
    EngineUnavailable(String),
    InvalidImage(String),
    TimedOut,
    RecognitionFailed(String),
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLanguageAvailable => {
                write!(
                    f,
                    "no Windows OCR language pack is installed; install a language pack in Windows Settings"
                )
            }
            Self::EngineUnavailable(msg) => write!(f, "WinRT OCR engine unavailable: {msg}"),
            Self::InvalidImage(msg) => write!(f, "invalid image for OCR: {msg}"),
            Self::TimedOut => write!(f, "OCR recognition timed out"),
            Self::RecognitionFailed(msg) => write!(f, "OCR recognition failed: {msg}"),
        }
    }
}

impl std::error::Error for OcrError {}
