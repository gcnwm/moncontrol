//! Report encoding/decoding errors shared by every model.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    BadHeader {
        expected: &'static str,
    },
    MissingTerminator {
        offset: usize,
    },
    /// `Convert.ToByte(value + 0x30)` would throw in the app.
    ByteOverflow {
        field: &'static str,
        value: i32,
    },
    /// Multi-digit decimal field outside what its digit count can hold.
    DigitsOverflow {
        field: &'static str,
        value: i32,
        max: i32,
    },
    /// A report handed to a model has the wrong size.
    BadLength {
        expected: usize,
        got: usize,
    },
    /// The model does not support this operation (e.g. a read-only model has no stored profiles).
    Unsupported {
        what: &'static str,
    },
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodecError::BadHeader { expected } => write!(f, "report header is not {expected:?}"),
            CodecError::MissingTerminator { offset } => write!(f, "report has no CR at payload offset {offset}"),
            CodecError::ByteOverflow { field, value } => write!(f, "{field}={value} cannot be encoded as value+0x30"),
            CodecError::DigitsOverflow { field, value, max } => write!(f, "{field}={value} outside 0..={max}"),
            CodecError::BadLength { expected, got } => write!(f, "report is {got} bytes, expected {expected}"),
            CodecError::Unsupported { what } => write!(f, "{what} is not supported on this model"),
        }
    }
}
impl std::error::Error for CodecError {}
